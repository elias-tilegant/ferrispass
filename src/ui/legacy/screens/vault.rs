use gpui::{
    AnyElement, AppContext as _, ClickEvent, Context, Hsla, InteractiveElement as _,
    IntoElement as _, MouseButton, MouseDownEvent, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{Sizable as _, h_flex, input::Input, menu::ContextMenuExt as _, v_flex};

use zeroize::Zeroizing;

use crate::app::services::one_time_code;
use crate::app::{
    AppState, CopyValueKind, SaveStatus, ShownEntry, SyncTone, VaultBrowserModel, VaultStatus,
    VaultSummary,
    actions::{
        CopyCode, CopyPassword, CopyUrl, CopyUsername, DeleteEntry, DeleteGroup, DuplicateEntry,
        EditEntry, LockVault, MoveEntryToGroup, NewEntry, NewGroup, NewSubgroup, OpenAddVault,
        OpenSettings, OpenSyncSettings, OpenVault, OpenVaultSwitcher, RenameGroupOp, SaveVault,
        SyncNow,
    },
};
use crate::domain::{FaviconImage, VaultEntry, VaultGroup, VaultSnapshot};
use crate::keepass::{OtpDisplay, SaveTrouble};
use crate::tr;
use crate::ui::app_shell::AppShell;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::CustomIcon;
use crate::ui::ds::typography::u;
use crate::ui::icons::AppIcon;
use crate::ui::palette;
use crate::ui::vm;
use crate::ui::widgets::atoms::{
    ChipTone, MOST_ROWS, chip, dot, label, line, paragraphs, plural, rows_left_out, section_heading,
};
use crate::ui::widgets::brand::brand;
use crate::ui::widgets::entry_chrome::favicon;
use crate::ui::widgets::interaction::{Interaction as _, Labelled as _, darken};
use crate::ui::widgets::password::strength_card;
use crate::ui::widgets::update_chip;

pub fn render(shell: &AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let state = shell.state().read(cx);
    let summary = state.summary();
    let save_status = state.save_status().clone();
    let update_status = state.update_status().clone();
    let vault_status = state.vault_status();
    let is_busy = matches!(vault_status, VaultStatus::Opening { .. });
    let is_open = matches!(vault_status, VaultStatus::Open { .. });
    let is_lock_pending = matches!(vault_status, VaultStatus::LockedPendingSave);

    // O(1) snapshot share - keeps render off the deep-clone path.
    let snapshot = match vault_status {
        VaultStatus::Open { document, .. } => Some(document.snapshot_rc()),
        _ => None,
    };
    let browser = state.vault_browser();

    let selection = browser
        .as_ref()
        .map(|b| b.selection.clone())
        .unwrap_or(crate::app::LibrarySelection::AllItems);
    let sidebar_el = sidebar(
        &summary,
        snapshot.as_deref(),
        &selection,
        shell.state().clone(),
        cx,
    )
    .into_any_element();
    let workspace_el = workspace(
        &summary,
        save_status,
        &update_status,
        browser,
        shell,
        cx,
        is_busy,
        is_open,
        is_lock_pending,
    )
    .into_any_element();

    h_flex()
        .size_full()
        .child(sidebar_el)
        .child(workspace_el)
        .into_any_element()
}

fn sidebar(
    summary: &VaultSummary,
    snapshot: Option<&VaultSnapshot>,
    selection: &crate::app::LibrarySelection,
    state_entity: gpui::Entity<AppState>,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    // Header chip text. `provider` is None when the vault is local-only;
    // `synced_at` is None in that case too. Fall back to a neutral "Local"
    // / "-" pair rather than showing stale OneDrive copy.
    let tags = snapshot.map_or(&[][..], |snapshot| &snapshot.tags);
    let provider = summary.provider.clone().unwrap_or_else(|| "Local".into());
    let synced_at = summary.synced_at.clone().unwrap_or_else(|| "-".into());
    // Header status dot + label now track the real sync health (via
    // summary.sync_tone) instead of always showing a green "Synced" the
    // moment a vault is open - so the header agrees with the bottom chip
    // and the Settings → Sync card. For Attention we reuse the live status
    // text ("Sign-in expired" / "Sync failed" / "Conflict") from synced_at.
    let (header_dot, header_label): (Hsla, SharedString) = match summary.sync_tone {
        SyncTone::Synced => (palette::green(), "Synced".into()),
        SyncTone::Connecting => (palette::blue(), "Syncing…".into()),
        SyncTone::Attention => (
            palette::orange(),
            summary
                .synced_at
                .clone()
                .map(Into::into)
                .unwrap_or_else(|| "Needs attention".into()),
        ),
        SyncTone::Waiting => (palette::text_muted(), crate::tr!("save.sync_waiting")),
        SyncTone::Neutral => (
            palette::text_muted(),
            if summary.is_open {
                "Local".into()
            } else {
                "Locked".into()
            },
        ),
    };
    let auto_merged = summary.auto_merged;
    let entry_count = summary.entries;
    // One walk over the tree per render instead of two; library_counts
    // tallies starred + has_otp inline without allocating the
    // `Vec<&VaultEntry>` that `entries_starred()`/`entries_with_otp()`
    // would have produced just to take `.len()`.
    let counts = snapshot
        .map(VaultSnapshot::library_counts)
        .unwrap_or_default();
    let starred_count = counts.starred;
    let twofa_count = counts.with_otp;

    // Borrow root + recycle-bin-id directly off the snapshot - `snapshot`
    // is held alive by the caller's `Arc<VaultSnapshot>`, so there's no
    // need to deep-clone the entire group tree (3 500 entries × ~200 B
    // per `VaultEntry` adds up fast on every frame).
    let root_group = snapshot.map(|s| &s.root);
    let recycle_bin_id = snapshot.and_then(|s| s.recycle_bin_id.as_deref());

    v_flex()
        .w(px(220.))
        .flex_shrink_0()
        .h_full()
        .bg(palette::sidebar())
        .border_r_1()
        .border_color(palette::border())
        .child(
            h_flex()
                .id("sidebar-vault-header")
                .gap_2()
                .items_center()
                .px_3p5()
                .pt_3()
                .pb_2()
                .hover(|s| s.bg(palette::panel()))
                .pressable()
                .on_click(cx.listener(|_: &mut AppShell, _: &ClickEvent, window, cx| {
                    window.dispatch_action(Box::new(OpenVaultSwitcher), cx);
                }))
                .child(brand(22.))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(palette::text())
                                .child(summary.title.clone()),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .text_xs()
                                .text_color(header_dot)
                                .child(dot(header_dot, 6.0))
                                .child(header_label),
                        ),
                )
                .child(
                    gpui_component::Icon::from(gpui_component::IconName::ChevronDown)
                        .with_size(gpui_component::Size::Size(px(12.)))
                        .text_color(palette::text_muted()),
                )
                .child(
                    div()
                        .id("sidebar-add-vault")
                        // 28 px is the macOS minimum for a comfortable click
                        // target; these were 16 to 24.
                        .size(px(28.))
                        .flex_shrink_0()
                        .labelled("Add a vault")
                        .rounded(px(5.))
                        .border_1()
                        .border_color(palette::border())
                        .bg(palette::panel())
                        .text_color(palette::text_muted())
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| {
                            s.border_color(palette::border_strong())
                                .text_color(palette::text())
                        })
                        .pressable()
                        .on_click(cx.listener(|_: &mut AppShell, _: &ClickEvent, window, cx| {
                            window.dispatch_action(Box::new(OpenAddVault), cx);
                            cx.stop_propagation();
                        }))
                        .child(
                            gpui_component::Icon::from(gpui_component::IconName::Plus)
                                .with_size(gpui_component::Size::Size(px(13.))),
                        ),
                ),
        )
        .child(
            v_flex()
                .id("sidebar-scroll")
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .py_2()
                .child(library_section(
                    selection,
                    entry_count,
                    starred_count,
                    state_entity.clone(),
                    cx,
                ))
                .child(groups_section(
                    root_group,
                    recycle_bin_id,
                    selection,
                    state_entity.clone(),
                    cx,
                ))
                .child(tags_section(
                    twofa_count,
                    tags,
                    selection,
                    state_entity.clone(),
                    cx,
                )),
        )
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .px_3()
                .py_2()
                .border_t_1()
                .border_color(palette::border())
                .text_xs()
                .text_color(palette::text_muted())
                .child(
                    gpui_component::Icon::from(AppIcon::Cloud)
                        .with_size(gpui_component::Size::Size(px(13.)))
                        .text_color(palette::blue()),
                )
                .child(
                    div()
                        .id("sidebar-sync-chip")
                        .flex_1()
                        .min_w(px(0.))
                        .hover(|s| s.text_color(palette::text()))
                        .pressable()
                        .on_click(cx.listener(|_: &mut AppShell, _: &ClickEvent, window, cx| {
                            window.dispatch_action(Box::new(OpenSyncSettings), cx);
                        }))
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .child(format!("{provider} · {synced_at}"))
                                .when_some(auto_merged, |this, n| {
                                    this.child(
                                        div()
                                            .h(px(16.))
                                            .px(px(5.))
                                            .rounded(px(4.))
                                            .bg(palette::blue_soft())
                                            .text_color(palette::blue())
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(format!("+{n}")),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .id("sidebar-settings")
                        .flex_shrink_0()
                        .size(px(28.))
                        .labelled("Settings")
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .hover(|s| s.bg(palette::panel()))
                        .pressable()
                        .child(
                            gpui_component::Icon::from(gpui_component::IconName::Settings)
                                .with_size(gpui_component::Size::Size(px(13.)))
                                .text_color(palette::text_muted()),
                        )
                        // Generic gear → General tab. The "go straight to
                        // Sync" route stays available via ⌘⇧, and via
                        // clicking the sync pill text on this same row
                        // (wired just above).
                        .on_click(cx.listener(|_: &mut AppShell, _: &ClickEvent, window, cx| {
                            window.dispatch_action(Box::new(OpenSettings), cx);
                        })),
                ),
        )
}

fn library_section(
    selection: &crate::app::LibrarySelection,
    entry_count: usize,
    starred_count: usize,
    state_entity: gpui::Entity<AppState>,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    use crate::app::LibrarySelection as L;

    v_flex()
        .gap_0p5()
        .pb_2()
        .child(div().px_3p5().pb_1().child(section_heading("Library")))
        .child(nav_row(
            NavRow {
                id: "lib-all".into(),
                icon: AppIcon::Key,
                label: "All items".into(),
                count: Some(entry_count),
                selected: selection.is_all_items(),
                icon_color: palette::blue(),
                target: L::AllItems,
            },
            state_entity.clone(),
            cx,
        ))
        .child(nav_row(
            NavRow {
                id: "lib-favorites".into(),
                icon: AppIcon::Star,
                label: "Favorites".into(),
                count: Some(starred_count),
                selected: selection.is_favorites(),
                icon_color: palette::orange(),
                target: L::Favorites,
            },
            state_entity.clone(),
            cx,
        ))
        .child(nav_row(
            NavRow {
                id: "lib-recent".into(),
                icon: AppIcon::Clock,
                label: "Recently used".into(),
                count: None,
                selected: selection.is_recently_used(),
                icon_color: palette::text_muted(),
                target: L::RecentlyUsed,
            },
            state_entity.clone(),
            cx,
        ))
        .child({
            // Trash gets the same drop wiring as group rows, but the
            // drop calls `delete_entry` (which lazily creates the
            // recycle bin if missing) - same semantics as the
            // explicit Delete button. Build the drop listener BEFORE
            // calling nav_row so the two cx borrows don't overlap (in
            // edition 2024 the `impl IntoElement` return captures cx).
            let drop_listener =
                cx.listener(move |shell: &mut AppShell, drag: &EntryDrag, window, cx| {
                    let entry_id = drag.entry_id.clone();
                    shell.run_mutation("Moved to Trash.", window, cx, |state, cx| {
                        state.delete_entry(&entry_id, cx)
                    });
                });
            let trash_row = nav_row(
                NavRow {
                    id: "lib-trash".into(),
                    icon: AppIcon::Trash,
                    label: "Trash".into(),
                    count: None,
                    selected: selection.is_trash(),
                    icon_color: palette::text_muted(),
                    target: L::Trash,
                },
                state_entity,
                cx,
            );
            div()
                .id("lib-trash-drop")
                .rounded(px(6.))
                .drag_over::<EntryDrag>(|this, _, _, _| {
                    this.bg(palette::orange_soft())
                        .border_1()
                        .border_color(palette::orange())
                })
                .on_drop(drop_listener)
                .child(trash_row)
        })
}

fn groups_section(
    root: Option<&VaultGroup>,
    recycle_bin_id: Option<&str>,
    selection: &crate::app::LibrarySelection,
    state_entity: gpui::Entity<AppState>,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    // Flatten the tree to a depth-tagged preorder list once, starting at
    // the database root so the root group is visible - KeePassXC does
    // the same, and entries that live directly at root would otherwise
    // be unreachable via the group nav (only via "All items"). Drops on
    // the root row move an entry back to top level. We deliberately
    // render the whole tree (no expand/collapse yet) because users
    // overwhelmingly want their structure visible at a glance;
    // collapsibility is a later polish.
    //
    // The recycle-bin group is dropped from the tree because it has its
    // own dedicated "Trash" affordance under the Library section -
    // surfacing it as a regular group here would just confuse the user
    // about where deleted entries live.
    let mut flat: Vec<(usize, &VaultGroup)> = Vec::new();
    fn collect<'a>(
        group: &'a VaultGroup,
        depth: usize,
        recycle_bin_id: Option<&str>,
        out: &mut Vec<(usize, &'a VaultGroup)>,
    ) {
        if recycle_bin_id == Some(group.id.as_str()) {
            return;
        }
        out.push((depth, group));
        // Skip children when the parent is collapsed. The flag lives on
        // the KeePass `Group::is_expanded` field, so collapse state is
        // persisted with the database and survives restarts and
        // round-trips through other clients.
        if !group.is_expanded {
            return;
        }
        for child in &group.groups {
            collect(child, depth + 1, recycle_bin_id, out);
        }
    }
    if let Some(root) = root {
        collect(root, 0, recycle_bin_id, &mut flat);
    }

    let selected_group = selection.group_id().unwrap_or_default().to_string();

    let mut col = v_flex().gap_0p5().pb_2().child(
        div().px_3p5().pb_1().child(
            h_flex()
                .items_center()
                .justify_between()
                .child(section_heading("Groups"))
                .child(
                    div()
                        .id("groups-add-btn")
                        .w(px(28.))
                        .h(px(28.))
                        .labelled("New group")
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .text_color(palette::text_muted())
                        .hover(|s| s.text_color(palette::text()).bg(palette::panel()))
                        .pressable()
                        .child(
                            gpui_component::Icon::from(gpui_component::IconName::Plus)
                                .with_size(gpui_component::Size::Size(px(12.))),
                        )
                        .on_click(cx.listener(|_: &mut AppShell, _: &ClickEvent, window, cx| {
                            window.dispatch_action(Box::new(NewGroup), cx);
                        })),
                ),
        ),
    );

    for (depth, group) in flat.iter().take(MOST_ROWS) {
        let depth = *depth;
        // Derived from the group's identity, not from its position in the
        // flattened list: expanding a folder inserts rows and used to
        // re-colour every group below it.
        let color = stable_accent(&group.id);
        let is_selected = group.id == selected_group;
        let group_id = group.id.clone();
        let count = group.entry_count();
        let has_children = !group.groups.is_empty();
        let is_expanded = group.is_expanded;
        let state_for_click = state_entity.clone();
        let group_id_for_drop = group.id.clone();
        let group_id_for_toggle = group.id.clone();
        let state_for_toggle = state_entity.clone();

        // Layout per row: [chevron column | nav_pill (flex_1)]. The
        // chevron and the pill are *siblings*, not nested - clicks on
        // the chevron toggle expansion without bubbling into the row's
        // select handler, matching the codebase pattern noted in
        // `password_row` (see "we don't have to manage stop_propagation").
        //
        // The chevron column is rendered even for leaf groups so all
        // rows align vertically; leaves just don't get an icon or a
        // listener.
        //
        // Depth-based left padding gives the tree shape. 12 px per
        // level lines up with the icon column and produces a readable
        // indent without eating the 220 px sidebar width even for
        // moderately deep trees (4-5 levels still fit).
        let group_id_for_menu = group.id.clone();
        let chevron_id = gpui::SharedString::from(format!("group-chev-{}", group.id));
        let chevron = if has_children {
            div()
                .id(chevron_id)
                .w(px(28.))
                .h(px(24.))
                .labelled(if is_expanded {
                    "Collapse group"
                } else {
                    "Expand group"
                })
                .flex()
                .items_center()
                .justify_center()
                .text_color(palette::text_muted())
                .hover(|s| s.text_color(palette::text()))
                .pressable()
                .child(
                    gpui_component::Icon::from(if is_expanded {
                        gpui_component::IconName::ChevronDown
                    } else {
                        gpui_component::IconName::ChevronRight
                    })
                    .with_size(gpui_component::Size::Size(px(11.))),
                )
                .on_click(cx.listener(move |_: &mut AppShell, _: &ClickEvent, _, cx| {
                    let id = group_id_for_toggle.clone();
                    state_for_toggle.update(cx, |state, cx| state.toggle_group_expanded(&id, cx));
                }))
                .into_any_element()
        } else {
            div().w(px(16.)).h(px(16.)).into_any_element()
        };

        col = col.child(
            h_flex()
                .id(gpui::SharedString::from(format!("group-drop-{}", group.id)))
                .pl(px(depth as f32 * 12.))
                .items_center()
                .rounded(px(6.))
                .drag_over::<EntryDrag>(|this, _, _, _| {
                    this.bg(palette::blue_soft())
                        .border_1()
                        .border_color(palette::blue())
                })
                .on_drop(
                    cx.listener(move |shell: &mut AppShell, drag: &EntryDrag, window, cx| {
                        let target = group_id_for_drop.clone();
                        let entry_id = drag.entry_id.clone();
                        shell.run_mutation("Entry moved.", window, cx, |state, cx| {
                            state.move_entry(&entry_id, &target, cx)
                        });
                    }),
                )
                .child(chevron)
                .child(div().flex_1().min_w_0().child(nav_pill(
                    gpui::SharedString::from(format!("group-{}", group.id)),
                    AppIcon::Note,
                    group.icon.as_ref(),
                    line(&group.name).into(),
                    Some(count),
                    is_selected,
                    color,
                    cx.listener(move |_: &mut AppShell, _: &ClickEvent, _, cx| {
                        let id = group_id.clone();
                        state_for_click.update(cx, |state, cx| {
                            state.select_group(id, cx);
                        });
                    }),
                )))
                .context_menu(move |menu, _, _| {
                    let gid = group_id_for_menu.clone();
                    menu.menu(
                        "New Subgroup…",
                        Box::new(NewSubgroup {
                            parent_group_id: gid.clone(),
                        }),
                    )
                    .separator()
                    .menu(
                        "Rename…",
                        Box::new(RenameGroupOp {
                            group_id: gid.clone(),
                        }),
                    )
                    .separator()
                    .menu("Delete…", Box::new(DeleteGroup { group_id: gid }))
                }),
        );
    }
    col.children(rows_left_out(flat.len(), "groups"))
}

fn tags_section(
    twofa_count: usize,
    tags: &[crate::domain::TagRow],
    selection: &crate::app::LibrarySelection,
    state_entity: gpui::Entity<AppState>,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    use crate::app::LibrarySelection as L;
    let selected_tag = selection.tag().unwrap_or_default();

    let mut column = v_flex()
        .gap_0p5()
        .pb_2()
        .child(div().px_3p5().pb_1().child(section_heading("Tags")))
        .child(nav_row(
            NavRow {
                id: "tag-2fa".into(),
                icon: AppIcon::Dot,
                label: "2FA enabled".into(),
                count: Some(twofa_count),
                selected: selection.is_totp_enabled(),
                icon_color: palette::blue(),
                target: L::TotpEnabled,
            },
            state_entity.clone(),
            cx,
        ));

    // The vault's own tags, not a fixed demo pair. Colour comes from the
    // name, so a tag keeps its colour as others come and go.
    for tag in tags.iter().take(MOST_ROWS) {
        let name = line(&tag.key);
        column = column.child(nav_row(
            NavRow {
                // Keyed by the lowercase spelling, not the label: the label
                // follows the vault and would move this row's identity, and
                // its selection, when a differently-cased spelling appears.
                // The length tells most of the long ones apart that are cut.
                id: format!("tag-{}-{name}", tag.key.len()).into(),
                icon: AppIcon::Dot,
                label: line(&tag.label).into(),
                count: Some(tag.entry_count),
                selected: selected_tag.eq_ignore_ascii_case(&tag.key),
                icon_color: stable_accent(&name),
                target: L::Tag(tag.key.clone()),
            },
            state_entity.clone(),
            cx,
        ));
    }
    column.children(rows_left_out(tags.len(), "tags"))
}

/// A colour derived from a name rather than from a position, so a tag or
/// group keeps its colour when the list around it changes. Expanding a folder
/// used to re-colour every group below it.
fn stable_accent(name: &str) -> Hsla {
    let palette_colors = [
        palette::blue(),
        palette::green(),
        palette::orange(),
        palette::yellow(),
        palette::red(),
    ];
    palette_colors[(name_hash(name) as usize) % palette_colors.len()]
}

/// The chip counterpart of [`stable_accent`]. Tag chips used to hard-code
/// orange for "Work" and green for "2FA", so two vaults with different tags
/// looked identical and a tag named after its group changed colour with it.
fn stable_chip_tone(name: &str) -> ChipTone {
    const TONES: [ChipTone; 4] = [
        ChipTone::Blue,
        ChipTone::Green,
        ChipTone::Orange,
        ChipTone::Gray,
    ];
    TONES[(name_hash(name) as usize) % TONES.len()]
}

/// Case-insensitive so a tag spelled two ways keeps one colour, matching how
/// the sidebar groups and selects tags.
fn name_hash(name: &str) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.to_lowercase().hash(&mut hasher);
    hasher.finish()
}

/// One clickable row in the sidebar's library or tag list.
struct NavRow {
    id: SharedString,
    icon: AppIcon,
    label: SharedString,
    count: Option<usize>,
    selected: bool,
    icon_color: Hsla,
    target: crate::app::LibrarySelection,
}

fn nav_row(
    row: NavRow,
    state_entity: gpui::Entity<AppState>,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    let NavRow {
        id,
        icon,
        label: label_text,
        count,
        selected,
        icon_color,
        target,
    } = row;
    nav_pill(
        id,
        icon,
        None,
        label_text,
        count,
        selected,
        icon_color,
        cx.listener(move |_: &mut AppShell, _: &ClickEvent, _, cx| {
            let target = target.clone();
            state_entity.update(cx, |state, cx| {
                state.select_library(target, cx);
            });
        }),
    )
}

/// Stateful nav row with hover state baked in. The element owns its `id`,
/// `on_click` handler, and `hover` style so we don't need a separate wrapper
/// (which would either swallow the inner background or create a click-vs-hover
/// region mismatch).
// `icon_image`, when Some, replaces the `AppIcon` glyph with a custom-icon
// image - used by group rows so KeePass `Icon::Custom(_)` shows the user's
// own bitmap instead of the generic note icon. Tinting doesn't apply to
// images (mirrors KeePassXC).
#[allow(clippy::too_many_arguments)]
fn nav_pill(
    id: gpui::SharedString,
    icon: AppIcon,
    icon_image: Option<&FaviconImage>,
    label_text: SharedString,
    count: Option<usize>,
    selected: bool,
    icon_color: Hsla,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl gpui::IntoElement {
    let fg = if selected {
        palette::panel()
    } else {
        palette::text()
    };
    let count_color = if selected {
        palette::panel()
    } else {
        palette::text_faint()
    };
    let icon_resolved = if selected {
        palette::panel()
    } else {
        icon_color
    };
    let label_owned = label_text;

    h_flex()
        .id(id.clone())
        .gap_2()
        .items_center()
        .h(px(26.))
        .mx(px(6.))
        .px_3()
        .rounded(px(5.))
        // Selected: solid blue. Unselected: transparent so the sidebar shows through,
        // letting the hover overlay (BORDER tone) produce a visible state change.
        .bg(if selected {
            palette::blue()
        } else {
            gpui::transparent_black()
        })
        .text_color(fg)
        .text_sm()
        .font_weight(if selected {
            gpui::FontWeight::MEDIUM
        } else {
            gpui::FontWeight::NORMAL
        })
        .when(!selected, |this| this.hover(|s| s.bg(palette::border())))
        .pressable()
        .on_click(on_click)
        .child(nav_pill_icon(&id, icon, icon_image, icon_resolved))
        .child(div().flex_1().min_w_0().truncate().child(label_owned))
        .when_some(count, |this, c| {
            this.child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(count_color)
                    .child(c.to_string()),
            )
        })
}

/// Render the leading 13×13 icon slot for a nav pill. Custom-icon image
/// (when present) takes priority over the `AppIcon` fallback. Like the
/// entry's icon in `entry_chrome::favicon` it is never drawn larger than it
/// is, and one too small to show anything leaves the slot to the glyph.
fn nav_pill_icon(
    id: &SharedString,
    icon: AppIcon,
    icon_image: Option<&FaviconImage>,
    icon_color: Hsla,
) -> AnyElement {
    let glyph = gpui_component::Icon::from(icon)
        .with_size(gpui_component::Size::Size(px(13.)))
        .text_color(icon_color);
    if let Some(image) = icon_image {
        return div()
            // Suffixed with the row's own id. Every group row shared the
            // literal "nav-pill-icon", and GPUI keys interactive state by id,
            // so sibling rows swapped hover and image state between them.
            .id(SharedString::from(format!("{id}-icon")))
            .size(px(13.))
            .rounded(px(3.))
            .overflow_hidden()
            .child(CustomIcon::new(image.clone(), px(13.), glyph))
            .into_any_element();
    }
    glyph.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn workspace(
    summary: &VaultSummary,
    save_status: SaveStatus,
    update_status: &crate::update::UpdateStatus,
    browser: Option<VaultBrowserModel>,
    shell: &AppShell,
    cx: &mut Context<AppShell>,
    is_busy: bool,
    is_open: bool,
    is_lock_pending: bool,
) -> impl gpui::IntoElement {
    let toolbar = workspace_toolbar(summary, update_status, shell, is_open, is_lock_pending, cx)
        .into_any_element();

    let content: AnyElement = if is_lock_pending {
        let (trouble, ways_out) = {
            let state = shell.state().read(cx);
            let trouble = state.save_trouble();
            let ways_out = LockedWaysOut {
                save_again: (trouble.is_some() && state.saving_again_can_help())
                    .then(|| matches!(state.save_status(), SaveStatus::Failed(_))),
                unlock: state.has_to_be_unlocked_to_save(),
                discard: state
                    .deferred_discard_is_offered()
                    .then(|| state.can_discard_deferred_saves()),
                discard_armed: state.discard_deferred_armed(),
                is_publishing: state.deferred_save_is_publishing(),
            };
            (trouble, ways_out)
        };
        locked_pending_panel(summary, trouble, ways_out, cx).into_any_element()
    } else if let Some(browser) = browser {
        vault_split(browser, shell, cx).into_any_element()
    } else if is_busy {
        opening_panel(summary).into_any_element()
    } else {
        empty_panel(summary, cx).into_any_element()
    };

    let trouble = shell.state().read(cx).save_trouble();
    let status = status_bar(summary, &save_status, trouble, is_lock_pending, cx).into_any_element();

    v_flex()
        .flex_1()
        .min_w(px(0.))
        .min_h(px(0.))
        .h_full()
        .overflow_hidden()
        .child(toolbar)
        .child(content)
        .child(status)
}

fn workspace_toolbar(
    _summary: &VaultSummary,
    update_status: &crate::update::UpdateStatus,
    shell: &AppShell,
    is_open: bool,
    is_lock_pending: bool,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    let search_input = shell.search_input().clone();
    h_flex()
        .h(px(48.))
        .flex_shrink_0()
        .px_3()
        .gap_2()
        .items_center()
        .border_b_1()
        .border_color(palette::border())
        .bg(palette::panel())
        .child(toolbar_button(
            "toolbar-new-entry",
            "New entry",
            Some(AppIcon::Key),
            true,
            is_open,
            cx.listener(|_: &mut AppShell, _: &ClickEvent, window, cx| {
                window.dispatch_action(Box::new(NewEntry), cx);
            }),
        ))
        .child(div().w(px(1.)).h(px(18.)).bg(palette::border()))
        .child(toolbar_button(
            "toolbar-group",
            "Group",
            Some(AppIcon::Note),
            false,
            is_open,
            cx.listener(|_: &mut AppShell, _: &ClickEvent, window, cx| {
                window.dispatch_action(Box::new(NewGroup), cx);
            }),
        ))
        .child(toolbar_button(
            "toolbar-sync",
            "Sync",
            Some(AppIcon::Sync),
            false,
            is_open,
            cx.listener(|_: &mut AppShell, _: &ClickEvent, window, cx| {
                window.dispatch_action(Box::new(SyncNow), cx);
            }),
        ))
        .child(div().flex_1())
        .children(update_chip(update_status, cx))
        .child(
            div()
                .w(px(280.))
                .child(Input::new(&search_input).cleanable(true).disabled(!is_open)),
        )
        .child(toolbar_button(
            if is_open {
                "toolbar-lock"
            } else {
                "toolbar-open"
            },
            if is_open { "Lock" } else { "Open vault" },
            Some(if is_open {
                AppIcon::Lock
            } else {
                AppIcon::Unlock
            }),
            false,
            !is_lock_pending,
            cx.listener(move |_: &mut AppShell, _: &ClickEvent, window, cx| {
                if is_open {
                    window.dispatch_action(Box::new(LockVault), cx);
                } else {
                    window.dispatch_action(Box::new(OpenVault), cx);
                }
            }),
        ))
}

fn toolbar_button(
    id: &'static str,
    text: impl Into<SharedString>,
    icon: Option<AppIcon>,
    primary: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl gpui::IntoElement {
    let (bg, fg, bd, hover_bg) = if primary {
        (
            palette::blue(),
            palette::panel(),
            palette::blue_hover(),
            palette::blue_hover(),
        )
    } else {
        (
            palette::panel(),
            palette::text(),
            palette::border_strong(),
            palette::border(),
        )
    };

    h_flex()
        .id(id)
        .debug_selector(move || id.to_string())
        .h(px(26.))
        .px(px(10.))
        .gap_1p5()
        .items_center()
        .rounded(px(6.))
        .bg(bg)
        .text_color(fg)
        .border_1()
        .border_color(bd)
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .when(enabled, |this| {
            this.hover_press(hover_bg).on_click(on_click)
        })
        .when(!enabled, |this| this.opacity(0.45))
        .when_some(icon, |this, i| {
            this.child(
                gpui_component::Icon::from(i)
                    .with_size(gpui_component::Size::Size(px(12.)))
                    .text_color(fg),
            )
        })
        .child(text.into())
}

#[derive(Clone, Copy)]
enum ActionStyle {
    Primary,
    Default,
}

#[derive(Clone, Copy)]
enum FooterStyle {
    Default,
    Danger,
}

/// Compact footer button (Edit / Delete / Restore / Confirm forever /
/// Cancel). Same dimensions as `action_button`'s default style but with an
/// `on_click` handler injected directly so the call site can control what
/// happens (no copy-to-clipboard wiring like `action_button`).
fn footer_button(
    id: &'static str,
    text: &'static str,
    style: FooterStyle,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    footer_button_if(true, id, text, style, on_click)
}

/// The same for a button that can't be pressed for the moment. It is dimmed
/// and keeps its place.
fn footer_button_if(
    enabled: bool,
    id: &'static str,
    text: &'static str,
    style: FooterStyle,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let (bg, fg, bd, hover_bg) = match style {
        FooterStyle::Default => (
            palette::panel(),
            palette::text(),
            palette::border_strong(),
            palette::border(),
        ),
        FooterStyle::Danger => (
            palette::red(),
            palette::panel(),
            palette::red(),
            darken(palette::red(), 0.10),
        ),
    };
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .h(px(28.))
        .px(px(12.))
        .rounded(px(6.))
        .bg(bg)
        .border_1()
        .border_color(bd)
        .text_color(fg)
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .flex()
        .items_center()
        .justify_center()
        .child(text)
        .when(enabled, |this| {
            this.hover_press(hover_bg).on_click(on_click)
        })
        .when(!enabled, |this| this.opacity(0.45))
        .into_any_element()
}

/// Same visual chrome as `action_button`, but the click routes to
/// `AppShell::launch_selected_entry` instead of a clipboard copy.
/// Lives next to `action_button` so the button row stays visually
/// consistent - the user shouldn't be able to tell at a glance that
/// "Open in SAP GUI" is structurally different from the Copy buttons.
fn launch_action_button(
    label: &'static str,
    icon: AppIcon,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    let (bg, fg, bd) = (palette::panel(), palette::text(), palette::border_strong());
    h_flex()
        .id("detail-launch")
        .h(px(28.))
        .px(px(12.))
        .gap_1p5()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(bg)
        .text_color(fg)
        .border_1()
        .border_color(bd)
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .hover_press(palette::border())
        .on_click(
            cx.listener(|shell: &mut AppShell, _: &ClickEvent, window, cx| {
                shell.launch_selected_entry(window, cx);
            }),
        )
        .child(
            gpui_component::Icon::from(icon)
                .with_size(gpui_component::Size::Size(px(12.)))
                .text_color(fg),
        )
        .child(label)
}

#[allow(clippy::too_many_arguments)]
fn action_button(
    id: &'static str,
    text: &'static str,
    icon: AppIcon,
    style: ActionStyle,
    enabled: bool,
    flex: bool,
    kind: CopyValueKind,
    state_entity: gpui::Entity<AppState>,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    let (bg, fg, bd) = match (style, enabled) {
        (ActionStyle::Primary, true) => (palette::blue(), palette::panel(), palette::blue_hover()),
        (ActionStyle::Primary, false) => (
            palette::sidebar(),
            palette::text_faint(),
            palette::border_strong(),
        ),
        (ActionStyle::Default, true) => {
            (palette::panel(), palette::text(), palette::border_strong())
        }
        (ActionStyle::Default, false) => {
            (palette::sidebar(), palette::text_faint(), palette::border())
        }
    };

    // Keeping `state_entity` in the signature avoids churn at the four call
    // sites; the copy now routes through AppShell, so the handle is unused.
    let _ = state_entity;

    // Feedback sits on the coloured element itself (it owns the `bg`), so the
    // hover genuinely recolours the painted surface - a transparent wrapper
    // would let the child paint over the hover fill, leaving no visible hover.
    // The `flex` primary ("Copy password") fills the row so it reads as the
    // emphasised action.
    let mut button = h_flex()
        .id(id)
        .h(px(28.))
        .px(px(12.))
        .gap_1p5()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(bg)
        .text_color(fg)
        .border_1()
        .border_color(bd)
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(
            gpui_component::Icon::from(icon)
                .with_size(gpui_component::Size::Size(px(12.)))
                .text_color(fg),
        )
        .child(text);
    if flex {
        button = button.flex_1();
    }
    if enabled {
        // Default buttons sit on the sidebar-coloured detail footer, so they
        // hover to `border()` (clearly darker than both white and the footer)
        // rather than `sidebar()` (which would merge into the footer).
        let hover_bg = match style {
            ActionStyle::Primary => palette::blue_hover(),
            ActionStyle::Default => palette::border(),
        };
        button = button.hover_press(hover_bg).on_click(cx.listener(
            move |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                shell.copy_selected_value(kind, window, cx);
            },
        ));
    }
    button
}

fn vault_split(
    browser: VaultBrowserModel,
    shell: &AppShell,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    let entries = std::rc::Rc::clone(&browser.entries);
    let selected_entry = browser.selected_entry.clone();
    let group_name = if browser.showing_search_results {
        "Search results".to_string()
    } else {
        selection_label(&browser.selection, &browser.snapshot)
    };
    let pending_group_delete = shell
        .pending_group_delete()
        .and_then(|id| browser.snapshot.find_group(id).map(DeletedGroupRow::of));
    // Deleted groups are invisible in the sidebar tree, so Trash is the only
    // place they can be seen or restored from.
    let deleted_groups = if browser.selection.is_trash() && !browser.showing_search_results {
        DeletedGroups::of(browser.snapshot.trashed_groups())
    } else {
        DeletedGroups::default()
    };

    h_flex()
        .flex_1()
        .min_h(px(0.))
        .min_w(px(0.))
        .overflow_hidden()
        .child(entry_list(
            EntryListModel {
                entries,
                group_name,
                search_query: browser.search_query.clone(),
                showing_search: browser.showing_search_results,
                selected_entry_id: browser.selected_entry_id.clone(),
                deleted_groups,
                pending_group_delete,
            },
            shell.state().clone(),
            shell.entry_list_scroll().clone(),
            cx,
        ))
        .child(entry_detail(
            selected_entry.clone(),
            browser.selected_strength,
            shell.pending_perma_delete().map(|s| s.to_string()),
            // When the user has the password reveal toggled, fetch the
            // decrypted value so the detail row can render it. Otherwise
            // pass `None` and the row stays masked.
            selected_entry.as_ref().and_then(|e| {
                if shell.is_password_revealed(&e.id) {
                    shell
                        .state()
                        .read(cx)
                        .copy_selected_value(crate::app::CopyValueKind::Password)
                } else {
                    None
                }
            }),
            selected_entry
                .as_ref()
                .is_some_and(|entry| shell.waits_for_code(&entry.id)),
            shell.state().clone(),
            cx,
        ))
}

fn selection_label(selection: &crate::app::LibrarySelection, snapshot: &VaultSnapshot) -> String {
    use crate::app::LibrarySelection as L;
    match selection {
        L::Group(id) => snapshot
            .find_group(id)
            .map_or_else(|| line(&snapshot.root.name), |group| line(&group.name)),
        L::AllItems => "All items".to_string(),
        L::Favorites => "Favorites".to_string(),
        L::RecentlyUsed => "Recently used".to_string(),
        L::Trash => "Trash".to_string(),
        L::Tag(name) => format!("Tag · {}", line(name)),
        L::TotpEnabled => "2FA enabled".to_string(),
    }
}

/// One row in the virtual entry list - either a section heading or an index
/// into the shared `Rc<Vec<VaultEntry>>` (avoids cloning entries per frame).
#[derive(Clone, Copy)]
enum ListRow {
    Header { label: &'static str, count: usize },
    Entry(usize),
}

/// A group sitting in the Recycle Bin, as the Trash view renders it.
struct DeletedGroupRow {
    id: String,
    name: String,
    entry_count: usize,
}

impl DeletedGroupRow {
    fn of(group: &VaultGroup) -> Self {
        Self {
            id: group.id.clone(),
            name: line(&group.name),
            entry_count: group.entry_count(),
        }
    }
}

/// The groups in the Trash.
#[derive(Default)]
struct DeletedGroups {
    /// As many as the list shows.
    rows: Vec<DeletedGroupRow>,
    all: usize,
}

impl DeletedGroups {
    fn of(groups: &[VaultGroup]) -> Self {
        let rows = groups.iter().take(MOST_ROWS);
        Self {
            rows: rows.map(DeletedGroupRow::of).collect(),
            all: groups.len(),
        }
    }
}

/// Everything the entry column needs from the browser model for one frame.
/// Bundled so the renderer keeps a readable signature as the Trash view adds
/// its own section.
struct EntryListModel {
    entries: std::rc::Rc<Vec<VaultEntry>>,
    group_name: String,
    search_query: String,
    showing_search: bool,
    selected_entry_id: Option<String>,
    /// Non-empty only while the user is looking at Trash.
    deleted_groups: DeletedGroups,
    /// Group awaiting delete confirmation, if any.
    pending_group_delete: Option<DeletedGroupRow>,
}

const ROW_HEIGHT: f32 = 56.0;
const ROW_GAP: f32 = 2.0;
const HEADER_HEIGHT: f32 = 28.0;

fn entry_list(
    model: EntryListModel,
    state_entity: gpui::Entity<AppState>,
    scroll_handle_for_virtual: gpui_component::VirtualListScrollHandle,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    let EntryListModel {
        entries,
        group_name,
        search_query,
        showing_search,
        selected_entry_id,
        deleted_groups,
        pending_group_delete,
    } = model;
    let total = entries.len();

    // Build the flat virtual-row list once per render. We store INDEX into the shared
    // Rc<Vec<VaultEntry>> rather than cloning each entry - keeps per-frame allocation
    // proportional to the number of rows, not the size of each entry's strings.
    let mut rows: Vec<ListRow> = Vec::with_capacity(total + 2);

    if showing_search {
        // During search the list is already sorted by relevance - splitting
        // out pinned entries first would scramble that order and bury the
        // best match below an unrelated starred entry.
        if total > 0 {
            rows.push(ListRow::Header {
                label: "Results",
                count: total,
            });
            rows.extend((0..total).map(ListRow::Entry));
        }
    } else {
        let mut starred_count = 0;
        let mut rest_count = 0;
        for entry in entries.iter() {
            if entry.starred {
                starred_count += 1;
            } else {
                rest_count += 1;
            }
        }

        if starred_count > 0 {
            rows.push(ListRow::Header {
                label: "Pinned",
                count: starred_count,
            });
            rows.extend(
                entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.starred)
                    .map(|(ix, _)| ListRow::Entry(ix)),
            );
        }
        if rest_count > 0 {
            rows.push(ListRow::Header {
                label: "All entries",
                count: rest_count,
            });
            rows.extend(
                entries
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| !e.starred)
                    .map(|(ix, _)| ListRow::Entry(ix)),
            );
        }
    }

    let item_sizes: std::rc::Rc<Vec<gpui::Size<gpui::Pixels>>> = std::rc::Rc::new(
        rows.iter()
            .map(|row| match row {
                ListRow::Header { .. } => gpui::size(px(0.), px(HEADER_HEIGHT)),
                ListRow::Entry(_) => gpui::size(px(0.), px(ROW_HEIGHT + ROW_GAP)),
            })
            .collect(),
    );

    let rows_rc: std::rc::Rc<Vec<ListRow>> = std::rc::Rc::new(rows);
    let entries_for_render = std::rc::Rc::clone(&entries);
    let selected_id_for_render = selected_entry_id.clone();
    let state_for_render = state_entity.clone();

    let body: gpui::AnyElement = if total == 0 {
        v_flex()
            .id("entry-list-empty")
            .flex_1()
            .min_h(px(0.))
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(palette::text_muted())
            .child("No entries")
            .into_any_element()
    } else {
        let scroll_handle = scroll_handle_for_virtual.clone();
        let virtual_list = gpui_component::v_virtual_list(
            cx.entity().clone(),
            "entry-list-virtual",
            item_sizes,
            move |_shell: &mut AppShell, range, _window, cx| {
                let rows = rows_rc.clone();
                let entries = std::rc::Rc::clone(&entries_for_render);
                let selected_id = selected_id_for_render.clone();
                let state_entity = state_for_render.clone();
                range
                    .map(|ix| -> gpui::AnyElement {
                        match rows.get(ix).copied() {
                            Some(ListRow::Header { label, count }) => {
                                list_section_heading(label, count).into_any_element()
                            }
                            Some(ListRow::Entry(entry_ix)) => {
                                let Some(entry) = entries.get(entry_ix) else {
                                    return div().into_any_element();
                                };
                                let is_selected = selected_id.as_deref() == Some(entry.id.as_str());
                                entry_row(entry, is_selected, state_entity.clone(), cx)
                                    .into_any_element()
                            }
                            None => div().into_any_element(),
                        }
                    })
                    .collect()
            },
        )
        .track_scroll(&scroll_handle);

        // Pattern lifted from gpui-component's virtual_list_story: the virtual list
        // needs a definite-height parent (`flex_1 + min_h:0` provides that inside the
        // panel column) AND a `relative + size_full` immediate parent so its internal
        // `size_full + overflow_scroll` resolves to a real scroll viewport. Without
        // the inner wrapper, flex layout can leave the list's height ambiguous and
        // mouse-wheel events don't bind to a scrollable bounds.
        v_flex()
            .id("entry-list-viewport")
            .flex_1()
            .min_h(px(0.))
            .relative()
            .size_full()
            .px_2()
            .child(virtual_list)
            .into_any_element()
    };

    v_flex()
        .h_full()
        .min_h(px(0.))
        .w(px(360.))
        .flex_shrink_0()
        .overflow_hidden()
        .border_r_1()
        .border_color(palette::border())
        .bg(palette::panel())
        .child(
            v_flex()
                .flex_shrink_0()
                .gap_2()
                .p_4()
                .border_b_1()
                .border_color(palette::border())
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(palette::text())
                                .child(group_name.to_string()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(palette::text_muted())
                                .child(plural(total, "entry", "entries")),
                        ),
                )
                .when(showing_search, |this| {
                    this.child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(palette::text_muted())
                            .child(format!("Results for \"{search_query}\" across the vault")),
                    )
                }),
        )
        .when_some(pending_group_delete, |this, group| {
            this.child(delete_group_confirmation(&group, cx))
        })
        .when(deleted_groups.all > 0, |this| {
            this.child(deleted_groups_section(&deleted_groups, cx))
        })
        .child(body)
}

/// Armed confirmation for deleting a group. Mirrors the "Delete forever"
/// strip on the entry detail panel: the destructive click is always the
/// second one, and it names what is about to move.
fn delete_group_confirmation(
    group: &DeletedGroupRow,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    let confirm_id = group.id.clone();
    let contents = plural(group.entry_count, "entry", "entries");
    v_flex()
        .flex_shrink_0()
        .gap_2()
        .m_2()
        .p_3()
        .rounded(px(8.))
        .bg(palette::orange_soft())
        .border_1()
        .border_color(palette::orange_border())
        .child(div().text_sm().text_color(palette::text()).child(format!(
            "Move \"{}\" and its {contents} to Trash?",
            group.name
        )))
        .child(
            div()
                .text_xs()
                .text_color(palette::text_muted())
                .child("Subgroups move with it. You can restore it from Trash."),
        )
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .id("group-delete-confirm")
                        .h(px(28.))
                        .px_3()
                        .rounded(px(5.))
                        .bg(palette::red())
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(palette::panel())
                        .flex()
                        .items_center()
                        .justify_center()
                        .pressable_dim()
                        .child("Move to Trash")
                        .on_click(cx.listener(
                            move |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                                shell.confirm_group_delete(&confirm_id, window, cx);
                            },
                        )),
                )
                .child(
                    div()
                        .id("group-delete-cancel")
                        .h(px(28.))
                        .px_3()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(palette::border_strong())
                        .text_xs()
                        .text_color(palette::text())
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover_press(palette::border())
                        .child("Cancel")
                        .on_click(cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
                            shell.cancel_group_delete(cx);
                        })),
                ),
        )
}

/// The "Deleted groups" band above the Trash entry list. Short by nature (a
/// deleted group is a deliberate act), so it is a plain column rather than a
/// second virtual list.
fn deleted_groups_section(
    groups: &DeletedGroups,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    let mut column = v_flex()
        .flex_shrink_0()
        .gap_1()
        .px_2()
        .pb_2()
        .child(list_section_heading("Deleted groups", groups.all));

    for group in &groups.rows {
        let group_id = group.id.clone();
        column = column.child(
            h_flex()
                .id(SharedString::from(format!("trashed-group-{}", group.id)))
                .h(px(40.))
                .px_3()
                .gap_2()
                .items_center()
                .rounded(px(6.))
                .bg(palette::sidebar())
                .border_1()
                .border_color(palette::border())
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(0.))
                        .child(
                            div()
                                .truncate()
                                .text_sm()
                                .text_color(palette::text())
                                .child(group.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(palette::text_faint())
                                .child(plural(group.entry_count, "entry", "entries")),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("restore-group-{}", group.id)))
                        .flex_shrink_0()
                        .h(px(28.))
                        .px_2p5()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(palette::border_strong())
                        .text_xs()
                        .text_color(palette::text())
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover_press(palette::border())
                        .child("Restore")
                        .on_click(cx.listener(
                            move |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                                shell.restore_group(&group_id, window, cx);
                            },
                        )),
                ),
        );
    }
    column.children(rows_left_out(groups.all, "groups"))
}

fn list_section_heading(label: &'static str, count: usize) -> impl gpui::IntoElement {
    h_flex()
        .gap_1()
        .px_3()
        .pt_2p5()
        .pb_1()
        .text_xs()
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(palette::text_faint())
        .child(label)
        .child(
            div()
                .font_weight(gpui::FontWeight::NORMAL)
                .child(format!("· {count}")),
        )
}

fn entry_row(
    entry: &VaultEntry,
    selected: bool,
    state_entity: gpui::Entity<AppState>,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    let entry_id = entry.id.clone();
    let title = line(&entry.title);
    let username = line(&entry.username);
    let url = line(&entry.url);
    let updated = entry.updated.clone().unwrap_or_default();
    let starred = entry.starred;
    let fav = entry.favicon.clone();
    let in_recycle_bin = entry.in_recycle_bin;
    let has_otp = entry.has_otp;
    let entry_id_for_menu = entry_id.clone();
    let state_for_menu = state_entity.clone();

    let bg = if selected {
        palette::blue_soft()
    } else {
        palette::panel()
    };
    let border = if selected {
        palette::blue_border()
    } else {
        palette::panel()
    };

    let drag_payload = EntryDrag {
        entry_id: entry_id.clone(),
        title: if title.trim().is_empty() {
            "(untitled)".to_string()
        } else {
            title.clone()
        },
    };

    let row = h_flex()
        .id(gpui::SharedString::from(format!("entry-{entry_id}")))
        .on_click(cx.listener(move |_: &mut AppShell, _: &ClickEvent, _, cx| {
            let id = entry_id.clone();
            state_entity.update(cx, |state, cx| state.select_entry(id, cx));
        }))
        // A right-click selects the row first, the way Finder does, so the
        // context menu's commands act on the entry under the pointer.
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |_: &mut AppShell, _: &MouseDownEvent, _, cx| {
                let id = entry_id_for_menu.clone();
                state_for_menu.update(cx, |state, cx| state.select_entry(id, cx));
            }),
        )
        // Drag-source. The closure builds a fresh preview entity
        // anchored at the cursor; GPUI handles offset + repaint.
        .on_drag(drag_payload, |drag, _offset, _window, cx| {
            let title = drag.title.clone();
            cx.new(|_| EntryDragPreview {
                title: title.into(),
            })
        })
        // `w_full` is essential here: without it the entry row sizes to its
        // *content* (favicon + title + tags) and the tag/time column ends up
        // snuggled against the title instead of pinned to the panel edge.
        // The virtual list passes us a `Definite` available width but a Div
        // without explicit width defaults to `auto` (content size).
        .w_full()
        .gap_2p5()
        .items_center()
        .h(px(56.))
        .flex_shrink_0()
        .p_2p5()
        .overflow_hidden()
        .rounded(px(6.))
        .bg(bg)
        .border_1()
        .border_color(border)
        .when(!selected, |this| {
            this.hover(|s| s.bg(palette::sidebar()).border_color(palette::border()))
        })
        .pressable()
        .child(favicon(&format!("row-{}", entry.id), &fav, 28.))
        .child(
            v_flex()
                .gap_0p5()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .min_w(px(0.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(palette::text())
                                .child(title),
                        )
                        .when(starred, |this| {
                            this.child(
                                gpui_component::Icon::from(gpui_component::IconName::StarFill)
                                    .with_size(gpui_component::Size::Size(px(11.)))
                                    .text_color(palette::orange()),
                            )
                        }),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(palette::text_muted())
                        .font_family("JetBrains Mono")
                        .child(if username.is_empty() {
                            if url.is_empty() { "-".to_string() } else { url }
                        } else {
                            username
                        }),
                ),
        )
        .child(
            v_flex()
                .items_end()
                .flex_shrink_0()
                .gap_1()
                .child({
                    let mut row = h_flex().gap_1();
                    for tag in entry.tags.iter().take(2) {
                        let tag = line(tag);
                        let tone = stable_chip_tone(&tag);
                        row = row.child(chip(tag, tone));
                    }
                    row
                })
                .child(
                    div()
                        .text_xs()
                        .whitespace_nowrap()
                        .text_color(palette::text_faint())
                        .child(updated),
                ),
        );

    if in_recycle_bin {
        // The Trash has its own Restore / Delete forever footer; none of the
        // commands below apply to an entry that is already deleted.
        return row.into_any_element();
    }
    row.context_menu(move |menu, _, _| {
        menu.menu("Edit…", Box::new(EditEntry))
            .menu("Duplicate", Box::new(DuplicateEntry))
            .menu("Move to Group…", Box::new(MoveEntryToGroup))
            .separator()
            .menu("Copy Username", Box::new(CopyUsername))
            .menu("Copy Password", Box::new(CopyPassword))
            .when(has_otp, |menu| {
                menu.menu("Copy One-Time Code", Box::new(CopyCode))
            })
            .menu("Copy URL", Box::new(CopyUrl))
            .separator()
            .menu("Move to Trash", Box::new(DeleteEntry))
    })
    .into_any_element()
}

fn entry_detail(
    selected: Option<ShownEntry>,
    selected_strength: Option<crate::keepass::StrengthReport>,
    pending_perma_delete: Option<String>,
    revealed_password: Option<Zeroizing<String>>,
    waits_for_code: bool,
    state_entity: gpui::Entity<AppState>,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    let body: AnyElement = match selected {
        Some(entry) => entry_detail_body(
            entry,
            selected_strength,
            pending_perma_delete,
            revealed_password,
            waits_for_code,
            state_entity,
            cx,
        )
        .into_any_element(),
        None => v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_1()
            .text_color(palette::text_muted())
            .child(
                div()
                    .text_base()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Select an entry"),
            )
            .child(div().text_sm().child("Entry details will appear here."))
            .into_any_element(),
    };

    v_flex()
        .flex_1()
        .min_w(px(0.))
        .min_h(px(0.))
        .h_full()
        .overflow_hidden()
        .bg(palette::sidebar())
        .border_l_1()
        .border_color(palette::border())
        .child(body)
}

fn entry_detail_body(
    entry: ShownEntry,
    selected_strength: Option<crate::keepass::StrengthReport>,
    pending_perma_delete: Option<String>,
    revealed_password: Option<Zeroizing<String>>,
    waits_for_code: bool,
    state_entity: gpui::Entity<AppState>,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    v_flex()
        .h_full()
        .min_h(px(0.))
        .min_w(px(0.))
        .overflow_hidden()
        .child(entry_detail_header(&entry, cx))
        .child(entry_detail_fields(
            &entry,
            selected_strength,
            revealed_password,
            waits_for_code,
            state_entity.clone(),
            cx,
        ))
        .child(entry_detail_footer(
            &entry,
            pending_perma_delete,
            state_entity,
            cx,
        ))
}

/// Identity: icon, title, group, timestamp, tags, favourite toggle.
fn entry_detail_header(entry: &VaultEntry, cx: &mut Context<AppShell>) -> impl gpui::IntoElement {
    let title = line(&entry.title);
    let group = entry
        .group_path
        .last()
        .map_or_else(|| "Vault root".to_string(), |name| line(name));
    let updated = entry.updated.clone();
    let starred = entry.starred;
    let entry_id_for_star = entry.id.clone();
    let fav = entry.favicon.clone();
    let has_tags = !entry.tags.is_empty();

    let mut chips_row = h_flex().gap_1().flex_wrap();
    for tag in entry.tags.iter().take(4) {
        let tag = line(tag);
        let tone = stable_chip_tone(&tag);
        chips_row = chips_row.child(chip(tag, tone));
    }

    div()
        .flex_shrink_0()
        .p_5()
        .border_b_1()
        .border_color(palette::border())
        .child(
            h_flex()
                .gap_3()
                .items_start()
                .child(div().flex_shrink_0().child(favicon(
                    &format!("detail-{}", entry.id),
                    &fav,
                    44.,
                )))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(0.))
                        .gap_1()
                        .child(
                            div()
                                .truncate()
                                .text_lg()
                                .font_weight(gpui::FontWeight::BOLD)
                                .child(title),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(palette::text_muted())
                                .child(match updated {
                                    Some(updated) => {
                                        format!("Updated {updated} · in {group}")
                                    }
                                    None => format!("in {group}"),
                                }),
                        )
                        .when(has_tags, |this| this.child(chips_row)),
                )
                .child(
                    div()
                        .id("entry-detail-star")
                        .flex_shrink_0()
                        .p_2()
                        .labelled(if starred {
                            "Remove from Favorites"
                        } else {
                            "Add to Favorites"
                        })
                        .rounded(px(6.))
                        .hover(|s| s.bg(palette::panel()))
                        .pressable()
                        .on_click(cx.listener(
                            move |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                                let id = entry_id_for_star.clone();
                                shell.toggle_starred(&id, window, cx);
                            },
                        ))
                        .child(
                            gpui_component::Icon::from(if starred {
                                gpui_component::IconName::StarFill
                            } else {
                                gpui_component::IconName::Star
                            })
                            .with_size(gpui_component::Size::Size(px(16.)))
                            .text_color(if starred {
                                palette::orange()
                            } else {
                                palette::text_faint()
                            }),
                        ),
                ),
        )
}

/// The field rows: username, password, URL, one-time code, notes, custom
/// fields.
/// Everything here is click-to-copy and reads from the snapshot.
fn entry_detail_fields(
    entry: &ShownEntry,
    selected_strength: Option<crate::keepass::StrengthReport>,
    revealed_password: Option<Zeroizing<String>>,
    waits_for_code: bool,
    state_entity: gpui::Entity<AppState>,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    let notes = paragraphs(&entry.notes);
    let has_password = entry.has_password;
    let has_otp = entry.has_otp;
    // Prefer the real zxcvbn report; fall back to the synthesized snapshot
    // value (length-based) when the entry has no decryptable password.
    let (strength, length, bits) = match selected_strength {
        Some(report) => (report.strength, report.length, Some(report.bits)),
        None => (entry.strength, entry.password_length, None),
    };
    let entry_for_url = entry.clone();
    let entry_id_for_password = entry.id.clone();
    let entry_id_for_reveal = entry.id.clone();

    let mut body_col = v_flex()
        .id("entry-detail-scroll")
        .flex_1()
        .min_h(px(0.))
        .min_w(px(0.))
        .overflow_y_scroll()
        .gap_3p5()
        .p_5()
        .child(clickable_field_row(
            "detail-row-username",
            "Username",
            value_or_dash(&entry.username),
            true,
            !entry.username.is_empty(),
            cx.listener(move |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                shell.copy_selected_value(crate::app::CopyValueKind::Username, window, cx);
            }),
        ))
        .child(password_row(
            has_password,
            revealed_password.clone(),
            cx.listener(move |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                let _ = entry_id_for_password;
                shell.copy_selected_value(crate::app::CopyValueKind::Password, window, cx);
            }),
            cx.listener(move |shell: &mut AppShell, _: &ClickEvent, _, cx| {
                shell.toggle_password_reveal(entry_id_for_reveal.clone(), cx);
            }),
        ))
        .child(clickable_field_row(
            "detail-row-url",
            "URL",
            value_or_dash(&entry.url),
            false,
            !entry.url.is_empty(),
            cx.listener(move |_: &mut AppShell, _: &ClickEvent, _, cx| {
                cx.open_url(&ensure_scheme(&entry_for_url.url));
            }),
        ));

    if has_otp {
        body_col = body_col.child(one_time_code_row(waits_for_code, &state_entity, cx));
    }

    body_col = body_col
        .child(
            v_flex().gap_1().child(label("Notes")).child(
                div()
                    .id("entry-detail-notes")
                    .min_h(px(54.))
                    // A long note used to push the strength card and the
                    // whole footer off the panel. It scrolls on its own now.
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .p_3()
                    .rounded(px(6.))
                    .bg(palette::panel())
                    .border_1()
                    .border_color(palette::border())
                    .text_xs()
                    .text_color(if notes.is_empty() {
                        palette::text_faint()
                    } else {
                        palette::text()
                    })
                    .child(if notes.is_empty() {
                        "No notes for this entry.".to_string()
                    } else {
                        notes
                    }),
            ),
        )
        .when(!entry.custom_fields.is_empty(), |this| {
            this.child(custom_fields_section(entry, cx))
        })
        .child(
            v_flex()
                .gap_1()
                .child(label("Password health"))
                .child(if has_password {
                    strength_card(strength, length, bits).into_any_element()
                } else {
                    div()
                        .p_3()
                        .rounded(px(6.))
                        .bg(palette::panel())
                        .border_1()
                        .border_color(palette::border())
                        .text_xs()
                        .text_color(palette::text_faint())
                        .child("No password stored for this entry.")
                        .into_any_element()
                }),
        );
    body_col
}

/// What a masked one-time code shows, whatever its digits.
const MASKED_CODE: &str = "••• •••";

/// Everything the detail panel says about a one-time code.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CodeTexts {
    pub(crate) label: String,
    pub(crate) shown: String,
}

/// The texts for `otp`, `None` when no code can be made from the entry's
/// field. They never hold a digit of the code: masked, with the time it has
/// left, or, while a copy waits for the next code, how long that takes.
pub(crate) fn code_texts(otp: Option<&OtpDisplay>, waits_for_code: bool) -> CodeTexts {
    let label = "One-time code";
    let Some(otp) = otp else {
        return CodeTexts {
            label: label.to_string(),
            shown: "-".to_string(),
        };
    };
    let seconds = one_time_code::countdown_seconds(otp.remaining);
    match (one_time_code::about_to_end(otp), waits_for_code) {
        (true, true) => CodeTexts {
            label: label.to_string(),
            shown: format!("New code in {seconds} s · Esc cancels"),
        },
        (true, false) => CodeTexts {
            label: format!("{label} · expires in {seconds} s"),
            shown: MASKED_CODE.to_string(),
        },
        (false, _) => CodeTexts {
            label: format!("{label} · {seconds} s"),
            shown: MASKED_CODE.to_string(),
        },
    }
}

/// The one-time code: masked, with the time it has left in the label. A click
/// copies it without showing it. The shell reads the code when it copies, so
/// no digit of it is in here.
///
/// The seconds are read with every render; the shell notifies `AppState` once
/// a second while the entry has a code. In its last five seconds the code
/// turns orange, and the label says so in words for anyone who cannot tell
/// the color. A copy then waits for the next code, and the row counts down to
/// it.
fn one_time_code_row(
    waits_for_code: bool,
    state_entity: &gpui::Entity<AppState>,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement + use<> {
    let now = one_time_code::now(cx);
    let otp = state_entity.read(cx).totp_for_selected_entry(now);
    let texts = code_texts(otp.as_ref(), waits_for_code);
    let ending = otp.as_ref().is_some_and(one_time_code::about_to_end);
    let (border_color, text_color) = if ending {
        (palette::orange(), palette::orange_deep())
    } else {
        (palette::border(), palette::text())
    };
    let mut row = div()
        .id("detail-totp-code")
        .debug_selector(|| "fp-detail-code".into())
        .h(px(34.))
        .w_full()
        .min_w(px(0.))
        .rounded(px(6.))
        .border_1()
        .border_color(border_color)
        .bg(palette::sidebar())
        .px_3()
        .py_2()
        .text_sm()
        .text_color(text_color)
        .truncate()
        // The dots stand where digits would; the countdown is a sentence.
        .when(!(ending && waits_for_code), |row| {
            row.font_family("JetBrains Mono")
        })
        .child(texts.shown);
    if otp.is_some() {
        row = row.hover_press(palette::panel()).on_click(cx.listener(
            |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                shell.copy_one_time_code(window, cx);
            },
        ));
    }
    v_flex()
        .gap_1()
        .min_w(px(0.))
        .child(label(texts.label))
        .child(row)
}

/// The action bar, which is three different bars: the armed permanent
/// delete, the recycle-bin actions, and the ordinary ones.
fn entry_detail_footer(
    entry: &VaultEntry,
    pending_perma_delete: Option<String>,
    state_entity: gpui::Entity<AppState>,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let has_password = entry.has_password;
    let username_present = !entry.username.is_empty();
    let url_present = !entry.url.is_empty();

    let in_trash = entry.in_recycle_bin;
    let entry_id_for_actions = entry.id.clone();
    let perma_armed = pending_perma_delete.as_deref() == Some(entry.id.as_str());

    // When the user has armed "Delete forever", we replace the entire footer
    // with a destructive confirmation strip - same height as the normal
    // footer, but only Cancel + the destructive primary remain. Hiding the
    // copy/restore actions has two benefits:
    //   1. Removes any chance of accidentally clicking the wrong button mid-
    //      confirmation.
    //   2. Avoids the 6-button layout that overflowed the panel and clipped
    //      the trailing buttons on narrow widths.
    let footer: AnyElement = if perma_armed {
        let confirm_id = entry_id_for_actions.clone();
        h_flex()
            .flex_shrink_0()
            .gap_2()
            .p_3()
            .items_center()
            .border_t_1()
            .border_color(palette::border())
            .bg(palette::orange_soft())
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_xs()
                    .text_color(palette::text())
                    .child("Permanently delete this entry?"),
            )
            .child(footer_button(
                "detail-perma-cancel",
                "Cancel",
                FooterStyle::Default,
                cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
                    shell.clear_perma_delete(cx);
                }),
            ))
            .child(footer_button(
                "detail-perma-confirm",
                "Delete forever",
                FooterStyle::Danger,
                cx.listener(move |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                    shell.confirm_perma_delete(confirm_id.clone(), window, cx);
                }),
            ))
            .into_any_element()
    } else {
        // Normal footer: trailing pair depends on trash vs. live entry.
        let trailing_primary = if in_trash {
            footer_button(
                "detail-restore-entry",
                "Restore",
                FooterStyle::Default,
                cx.listener(|shell: &mut AppShell, _: &ClickEvent, window, cx| {
                    shell.restore_selected_entry(window, cx);
                }),
            )
        } else {
            footer_button(
                "detail-edit-entry",
                "Edit",
                FooterStyle::Default,
                cx.listener(|shell: &mut AppShell, _: &ClickEvent, window, cx| {
                    shell.begin_edit_selected_entry(window, cx);
                }),
            )
        };
        let trailing_secondary = if in_trash {
            let arm_id = entry_id_for_actions.clone();
            footer_button(
                "detail-perma-arm",
                "Delete forever",
                FooterStyle::Danger,
                cx.listener(move |shell: &mut AppShell, _: &ClickEvent, _, cx| {
                    shell.arm_perma_delete(arm_id.clone(), cx);
                }),
            )
        } else {
            footer_button(
                "detail-delete-entry",
                "Delete",
                FooterStyle::Default,
                cx.listener(|shell: &mut AppShell, _: &ClickEvent, window, cx| {
                    shell.delete_selected_entry(window, cx);
                }),
            )
        };

        // The Launch button is conditional on a registered launcher
        // matching the entry (currently: SAP GUI for entries with a
        // `SAP_CONN` custom field). When present we promote it to its
        // own row above the action row - putting it inline with the
        // five other buttons overflows narrow detail panels and clipped
        // the trailing Delete button.
        let launcher = crate::launch::primary_launcher_for(entry);

        let action_row = h_flex()
            .flex_shrink_0()
            .gap_2()
            .child(action_button(
                "detail-copy-password",
                "Copy password",
                AppIcon::Key,
                ActionStyle::Primary,
                has_password,
                true,
                CopyValueKind::Password,
                state_entity.clone(),
                cx,
            ))
            .child(action_button(
                "detail-copy-username",
                "User",
                AppIcon::Note,
                ActionStyle::Default,
                username_present,
                false,
                CopyValueKind::Username,
                state_entity.clone(),
                cx,
            ))
            .child(action_button(
                "detail-copy-url",
                "URL",
                AppIcon::Cloud,
                ActionStyle::Default,
                url_present,
                false,
                CopyValueKind::Url,
                state_entity.clone(),
                cx,
            ))
            .child(trailing_primary)
            .child(trailing_secondary);

        v_flex()
            .flex_shrink_0()
            .gap_2()
            .p_3()
            .border_t_1()
            .border_color(palette::border())
            .when_some(launcher, |this, l| {
                this.child(h_flex().flex_shrink_0().child(launch_action_button(
                    l.label(),
                    AppIcon::Cloud,
                    cx,
                )))
            })
            .child(action_row)
            .into_any_element()
    };
    footer
}

/// "Additional fields" section in the detail panel - read-only list
/// of `entry.custom_fields` with click-to-copy on every row. Protected
/// values render as `••••` until copy; clicking a protected row puts
/// the cleartext on the clipboard and triggers the standard auto-clear
/// timer, just like the password copy button.
///
/// Hidden when the entry has no custom fields (the caller gates the
/// whole section behind `.when(!entry.custom_fields.is_empty(), …)`).
fn custom_fields_section(entry: &ShownEntry, cx: &mut Context<AppShell>) -> impl gpui::IntoElement {
    let mut col = v_flex().gap_1().child(label("Additional fields"));
    for (place, cf) in entry.custom_fields.iter().enumerate().take(MOST_ROWS) {
        let key_label = line(&cf.key);
        let display: SharedString = if cf.protected {
            "••••".into()
        } else if cf.value.is_empty() {
            "-".into()
        } else {
            line(&cf.value).into()
        };
        let copyable = !cf.value.is_empty();
        // Keyed by the entry and the field, not by row position: switching
        // between two entries with different field lists reused interactive
        // state across unrelated rows.
        // The length tells most of the long names apart that are cut.
        let row_id = format!("detail-cf-{}-{}-{key_label}", entry.id, cf.key.len());
        let mut row = h_flex()
            .id(SharedString::from(row_id))
            .gap_2()
            .items_center()
            .h(px(34.))
            .px_3()
            .rounded(px(6.))
            .bg(palette::panel())
            .border_1()
            .border_color(palette::border())
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(palette::text_muted())
                    .min_w(px(110.))
                    .child(key_label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_xs()
                    .text_color(if copyable {
                        palette::text()
                    } else {
                        palette::text_faint()
                    })
                    .font_family("JetBrains Mono")
                    .child(display),
            );
        if copyable {
            let entry = entry.clone();
            row = row.hover_press(palette::border()).on_click(cx.listener(
                move |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                    let key = &entry.custom_fields[place].key;
                    shell.copy_custom_field(&entry.id, key, window, cx);
                },
            ));
        }
        col = col.child(row);
    }
    col.children(rows_left_out(entry.custom_fields.len(), "fields"))
}

/// Click-to-act detail row used for username (copy) and URL (open in
/// browser). Visual shape matches the old `detail_row` widget so swapping
/// between row kinds in `entry_detail_body` doesn't shift the layout.
/// `enabled = false` paints the row in a muted style and skips the
/// click handler - used when the field is empty (`"-"`).
fn clickable_field_row<F>(
    id: &'static str,
    label_text: &'static str,
    display: String,
    mono: bool,
    enabled: bool,
    on_click: F,
) -> AnyElement
where
    F: Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
{
    // The clickable value box owns its own `bg(sidebar())` on the *stateful*
    // element so `hover_press` recolours the surface that's actually painted
    // (the box sits on the same sidebar-coloured detail panel, so it only
    // reads as interactive once it lightens to `panel()` on hover - matching
    // the adjacent password value box).
    let mut row = div().id(id).child(label_widget(label_text));
    if enabled {
        row = row.child(
            div()
                .id(gpui::SharedString::from(format!("{id}-inner")))
                .h(px(34.))
                .w_full()
                .min_w(px(0.))
                .rounded(px(6.))
                .border_1()
                .border_color(palette::border())
                .bg(palette::sidebar())
                .px_3()
                .py_2()
                .text_sm()
                .text_color(palette::text())
                .truncate()
                .when(mono, |this| this.font_family("JetBrains Mono"))
                .hover_press(palette::panel())
                .on_click(on_click)
                .child(display),
        );
    } else {
        let _ = on_click;
        row = row.child(
            div()
                .h(px(34.))
                .w_full()
                .min_w(px(0.))
                .rounded(px(6.))
                .border_1()
                .border_color(palette::border())
                .bg(palette::sidebar())
                .px_3()
                .py_2()
                .text_sm()
                .text_color(palette::text_faint())
                .truncate()
                .when(mono, |this| this.font_family("JetBrains Mono"))
                .child(display),
        );
    }
    v_flex().gap_1().min_w(px(0.)).child(row).into_any_element()
}

/// Password detail row: masked or revealed value with a click-to-copy
/// area on the left and an eye-icon reveal toggle on the right. Click
/// targets are siblings (not nested), so neither bubbles into the
/// other - we don't have to manage `stop_propagation`.
fn password_row<F1, F2>(
    has_password: bool,
    revealed_value: Option<Zeroizing<String>>,
    on_click_copy: F1,
    on_click_reveal: F2,
) -> AnyElement
where
    F1: Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    F2: Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
{
    if !has_password {
        // Mirror the old "Not set" presentation - non-clickable, faint.
        return clickable_field_row(
            "detail-row-password",
            "Password",
            "Not set".to_string(),
            false,
            false,
            |_, _, _| {},
        );
    }

    let revealed = revealed_value.is_some();
    // Unwrapped into the element tree, which owns it for the frame. GPUI has
    // no zeroizing string type, so the wrapper ends here; the point of it was
    // the long-lived copy on the way in, not this one.
    let display = revealed_value
        .map(|value| line(&value))
        .unwrap_or_else(|| "••••••••••••••••".to_string());

    let value_box = div()
        .id("detail-row-password-value")
        .flex_1()
        .min_w(px(0.))
        .h(px(34.))
        .rounded(px(6.))
        .border_1()
        .border_color(palette::border())
        .bg(palette::sidebar())
        .px_3()
        .py_2()
        .text_sm()
        .truncate()
        .font_family("JetBrains Mono")
        .hover_press(palette::panel())
        .on_click(on_click_copy)
        .child(display);

    let reveal_button = div()
        .id("detail-row-password-reveal")
        .labelled(if revealed {
            "Hide password"
        } else {
            "Show password"
        })
        .flex_shrink_0()
        .h(px(34.))
        .w(px(34.))
        .rounded(px(6.))
        .border_1()
        .border_color(palette::border())
        .bg(palette::sidebar())
        .flex()
        .items_center()
        .justify_center()
        .hover_press(palette::panel())
        .on_click(on_click_reveal)
        .child(
            gpui_component::Icon::from(if revealed {
                gpui_component::IconName::EyeOff
            } else {
                gpui_component::IconName::Eye
            })
            .with_size(gpui_component::Size::Size(px(14.)))
            .text_color(if revealed {
                palette::blue()
            } else {
                palette::text_muted()
            }),
        );

    v_flex()
        .gap_1()
        .min_w(px(0.))
        .child(label_widget("Password"))
        .child(
            h_flex()
                .gap_2()
                .min_w(px(0.))
                .child(value_box)
                .child(reveal_button),
        )
        .into_any_element()
}

/// Inline copy of `widgets::password::label` (private over there) so
/// the click-row helpers can render the same caption style without
/// re-exporting it.
fn label_widget(text: &'static str) -> AnyElement {
    div()
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(palette::text_muted())
        .child(text)
        .into_any_element()
}

/// Prepend `https://` to bare URLs so `cx.open_url` doesn't fail on
/// `github.com`-style entries. Schemes already present (`http://`,
/// `https://`) are left untouched. Other schemes (`mailto:`, `ftp:`,
/// …) get rewritten - KeePass URL fields almost always hold web URLs,
/// and the user can always add the scheme explicitly if needed.
fn ensure_scheme(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    }
}

fn value_or_dash(value: &str) -> String {
    if value.is_empty() {
        "-".to_string()
    } else {
        line(value)
    }
}

fn empty_panel(summary: &VaultSummary, cx: &mut Context<AppShell>) -> impl gpui::IntoElement {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_3()
        .p_6()
        .child(
            div()
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(palette::text())
                .child(summary.title.clone()),
        )
        .child(
            div()
                .text_sm()
                .text_color(palette::text_muted())
                .child(summary.subtitle.clone()),
        )
        .child(toolbar_button(
            "empty-open-vault",
            "Open vault",
            Some(AppIcon::Unlock),
            true,
            true,
            cx.listener(|_: &mut AppShell, _: &ClickEvent, window, cx| {
                window.dispatch_action(Box::new(OpenVault), cx);
            }),
        ))
}

/// What the screen of a lock that waits for a save offers.
struct LockedWaysOut {
    /// "Save again", unless that can't help, and whether it can be pressed. It
    /// can't while a try is running.
    save_again: Option<bool>,
    /// Instead of it, the way back to a vault that needs somebody to look at
    /// it.
    unlock: bool,
    /// "Discard changes and lock", as for "Save again".
    discard: Option<bool>,
    discard_armed: bool,
    is_publishing: bool,
}

/// FerrisPass tries again by itself while somebody looks at this, so nothing a
/// try changes may move a button: the text stands above the middle and the
/// buttons below it, and a button that can't be pressed for the moment stays
/// where it is.
fn locked_pending_panel(
    summary: &VaultSummary,
    trouble: Option<SaveTrouble>,
    ways_out: LockedWaysOut,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    let explanation = match trouble {
        Some(trouble) => vm::save::not_saved(trouble, true).in_full(),
        None => summary.subtitle.clone().into(),
    };
    let half = || {
        v_flex()
            .flex_1()
            .flex_basis(px(0.))
            .w_full()
            .items_center()
            .gap_3()
    };
    let text = half()
        .justify_end()
        .child(
            div()
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(palette::text())
                .child(summary.title.clone()),
        )
        .child(
            div()
                .max_w(px(560.))
                .text_sm()
                .text_center()
                .text_color(palette::text_muted())
                .child(explanation),
        );
    let buttons = half()
        .when_some(ways_out.save_again, |this, enabled| {
            this.child(toolbar_button(
                "locked-retry-save",
                tr!("save.again"),
                Some(AppIcon::Sync),
                true,
                enabled,
                cx.listener(|_: &mut AppShell, _: &ClickEvent, window, cx| {
                    window.dispatch_action(Box::new(SaveVault), cx);
                }),
            ))
        })
        .when(ways_out.unlock, |this| {
            this.child(toolbar_button(
                "locked-unlock-unsaved",
                tr!("save.unlock"),
                Some(AppIcon::Unlock),
                true,
                true,
                cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
                    shell
                        .state()
                        .update(cx, |state, cx| state.unlock_unsaved_vault(cx));
                }),
            ))
        })
        // Escape hatch: when every remaining save has failed for good
        // (volume unmounted, disk full), retry alone would wedge the app -
        // quit is vetoed while saves are pending.
        .when_some(ways_out.discard, |this, enabled| {
            if ways_out.discard_armed {
                this.child(confirm_discard(enabled, cx))
            } else {
                this.child(toolbar_button(
                    "locked-discard-arm",
                    "Discard changes and lock…",
                    None,
                    ways_out.save_again.is_none() && !ways_out.unlock,
                    enabled,
                    cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
                        shell.state().update(cx, |state, cx| {
                            state.arm_discard_deferred(true, cx);
                        });
                    }),
                ))
            }
        })
        .when(ways_out.is_publishing, |this| {
            this.child(
                div()
                    .max_w(px(560.))
                    .text_sm()
                    .text_center()
                    .text_color(palette::red())
                    .child(
                        "The save has started publishing and cannot be interrupted safely. If storage remains unresponsive, macOS Force Quit is the only escape; the file may already contain these changes.",
                    ),
            )
        });
    v_flex().flex_1().gap_3().p_6().child(text).child(buttons)
}

fn confirm_discard(enabled: bool, cx: &mut Context<AppShell>) -> impl gpui::IntoElement {
    v_flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_sm()
                .text_color(palette::red())
                .child("The unsaved changes will be lost permanently."),
        )
        .child(
            h_flex()
                .gap_2()
                .child(footer_button_if(
                    enabled,
                    "locked-discard-confirm",
                    "Discard and lock",
                    FooterStyle::Danger,
                    cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
                        shell.state().update(cx, |state, cx| {
                            state.discard_deferred_saves_and_lock(cx);
                        });
                    }),
                ))
                .child(footer_button(
                    "locked-discard-cancel",
                    "Cancel",
                    FooterStyle::Default,
                    cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
                        shell.state().update(cx, |state, cx| {
                            state.arm_discard_deferred(false, cx);
                        });
                    }),
                )),
        )
}

fn opening_panel(summary: &VaultSummary) -> impl gpui::IntoElement {
    v_flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_2()
        .p_6()
        .child(
            div()
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .child(summary.title.clone()),
        )
        .child(
            div()
                .text_sm()
                .text_color(palette::text_muted())
                .child(summary.subtitle.clone()),
        )
        // Argon2 takes about half a second on a modern Mac and much longer on
        // a vault with high KDF parameters. Without a moving indicator that
        // wait looks like the app has stopped.
        .child(crate::ui::widgets::progress::working("Decrypting vault…"))
}

fn status_bar(
    summary: &VaultSummary,
    save_status: &SaveStatus,
    trouble: Option<SaveTrouble>,
    locked: bool,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    h_flex()
        .h(px(24.))
        .flex_shrink_0()
        .gap_3()
        .items_center()
        .px_3()
        .border_t_1()
        .border_color(palette::border())
        .bg(palette::sidebar())
        .text_xs()
        .text_color(palette::text_muted())
        .font_family("JetBrains Mono")
        .child(
            h_flex()
                .debug_selector(|| "status-lock".to_string())
                .flex_shrink_0()
                .gap_1()
                .items_center()
                // The dot was unconditionally green, so a locked vault read
                // as healthy. It is the only lock indicator in the bar, and
                // it was carrying the wrong half of the information.
                .child(dot(
                    if summary.is_open {
                        palette::green()
                    } else {
                        palette::red()
                    },
                    6.0,
                ))
                .child(if summary.is_open {
                    "Unlocked"
                } else {
                    "Locked"
                }),
        )
        // In a narrow window this gives way before the reason why the vault is
        // not saved does.
        .child(div().min_w_0().truncate().child(format!(
            "{} · {}",
            plural(summary.entries, "entry", "entries"),
            plural(summary.groups, "group", "groups")
        )))
        .child(div().flex_1())
        .child(save_status_pill(save_status, trouble, locked, cx))
}

/// Right-aligned save indicator. Three visual modes:
///
/// * **Idle / Saved** → green dot + "Saved". The Idle and Saved cases collapse
///   visually because for the user they mean the same thing: the on-disk file
///   matches the in-memory state. Distinguishing them would just be noise.
/// * **Saving** → muted dot + "Saving…". Auto-save runs in the background, so
///   this state is usually visible only for the ~500 ms Argon2 KDF window.
/// * **Failed** → red dot + the reason in a few words, never cut off, and a
///   button that opens the sheet with the rest. With two versions of the same
///   thing it leads to the question about them, by the same `SaveVault` action
///   that `cmd-s` triggers. Behind the lock the screen above says all of it.
fn save_status_pill(
    status: &SaveStatus,
    trouble: Option<SaveTrouble>,
    locked: bool,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    match status {
        SaveStatus::Idle | SaveStatus::Saved => h_flex()
            .gap_1()
            .items_center()
            .child(dot(palette::green(), 6.0))
            .child("Saved")
            .into_any_element(),
        SaveStatus::Saving => h_flex()
            .gap_1()
            .items_center()
            .child(dot(palette::text_faint(), 6.0))
            .child("Saving…")
            .into_any_element(),
        SaveStatus::Failed(msg) => {
            let trouble = trouble.unwrap_or_default();
            let text = vm::save::not_saved(trouble, locked);
            let in_full = match trouble {
                // Without a better name, macOS's own words help more.
                SaveTrouble::Other => format!("{} ({msg})", text.in_full()).into(),
                _ => text.in_full(),
            };
            let button = (!locked).then(|| status_bar_help(vm::save::InTheBar::of(trouble), cx));
            h_flex()
                .flex_shrink_0()
                .gap_2()
                .items_center()
                .child(
                    h_flex()
                        .id("status-save-failed")
                        .debug_selector(|| "status-save-failed".to_string())
                        .role(Role::Label)
                        .aria_value(text.in_short.clone())
                        .gap_1()
                        .items_center()
                        .labelled(in_full)
                        .child(dot(palette::red(), 6.0))
                        .child(div().text_color(palette::red()).child(text.in_short)),
                )
                .children(button)
                .into_any_element()
        }
    }
}

/// The button next to the reason why the vault is not saved. It is lower than
/// any button of the design system, because the bar is.
fn status_bar_help(help: vm::save::InTheBar, cx: &mut Context<AppShell>) -> gpui::AnyElement {
    let focus = cx.ds().colors.focus_ring.hsla;
    gpui_base::Button::new("status-save-help")
        .accessibility_label(help.label())
        .debug_selector(|| "status-save-help".to_string())
        .flex_shrink_0()
        .h(u(18.))
        .px(px(8.))
        .rounded(px(4.))
        .border_1()
        .border_color(palette::border_strong())
        .focus_visible(move |this| this.border_2().border_color(focus))
        .bg(palette::panel())
        .text_color(palette::text())
        .flex()
        .items_center()
        .justify_center()
        .hover_press(palette::border())
        .child(help.label())
        .on_click(cx.listener(
            move |shell: &mut AppShell, _: &ClickEvent, window, cx| match help {
                vm::save::InTheBar::WhatToDo => shell.show_save_advice(window, cx),
                vm::save::InTheBar::Choose => {
                    window.dispatch_action(Box::new(SaveVault), cx);
                }
            },
        ))
        .into_any_element()
}

// ============================================================
// Drag-and-drop: relocate entries between groups
// ============================================================

/// Payload that travels with an entry-row drag. Carries the id (for
/// the move) and the title (for the drag preview that follows the
/// cursor). Captured as `T` in `on_drag::<EntryDrag, _>(...)`.
#[derive(Clone)]
pub struct EntryDrag {
    pub entry_id: String,
    pub title: String,
}

/// Tiny floating chip rendered as the drag preview. GPUI requires the
/// preview to be a `Render` entity, so this gets `cx.new`-ed inside
/// the `on_drag` constructor.
pub struct EntryDragPreview {
    title: gpui::SharedString,
}

impl Render for EntryDragPreview {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl gpui::IntoElement {
        h_flex()
            .h(px(28.))
            .px(px(10.))
            .rounded(px(6.))
            .bg(palette::panel())
            .border_1()
            .border_color(palette::blue_border())
            .text_xs()
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(palette::text())
            .items_center()
            .gap_1p5()
            .child(
                gpui_component::Icon::from(AppIcon::Note)
                    .with_size(gpui_component::Size::Size(px(11.)))
                    .text_color(palette::blue()),
            )
            .child(self.title.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every row of it is drawn in every frame.
    #[test]
    fn the_trash_shows_only_so_many_groups() {
        let groups = vec![VaultGroup::default(); MOST_ROWS + 1];
        let shown = DeletedGroups::of(&groups);
        assert_eq!((shown.rows.len(), shown.all), (MOST_ROWS, MOST_ROWS + 1));
    }
}
