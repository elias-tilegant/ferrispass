//! The places at the side, the state of the sync, and the lock.
//!
//! The model says which rows there are. A row shows the number of its entries
//! nowhere: the head of the list does, for the place that is shown. Nothing
//! says whether a vault belongs to a team or to one person, so each has the
//! mark of an own one.

use gpui::{
    AnyElement, App, ClickEvent, Context, IntoElement as _, Render, ScrollHandle, SharedString,
    Styled as _, WeakEntity, Window, div, point, prelude::ParentElement as _, px,
};

use super::{MainView, on};
use crate::app::Overlay;
use crate::app::actions::{MainToggleSidebar, OpenReconnect, SaveVault, SyncNow};
use crate::app::read::VaultStanding;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::Chest;
use crate::ui::ds::components::main_window::{
    PlaceRow, PlaceZone, Sidebar, SyncLine, SyncState as Mark, Tool, VaultMark,
};
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::vm::main::{EndSign, Place, SidebarItem, SidebarRow, SidebarVm, SyncState, Zone};

pub(super) struct SidebarPane {
    main: WeakEntity<MainView>,
    scroll: ScrollHandle,
    #[cfg(test)]
    pub drawn: usize,
}

impl SidebarPane {
    pub fn new(main: WeakEntity<MainView>) -> Self {
        Self {
            main,
            scroll: ScrollHandle::new(),
            #[cfg(test)]
            drawn: 0,
        }
    }

    pub fn forget(&mut self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
    }
}

/// A row of the sidebar with its number among all rows, which its id is.
type Numbered<'a> = (usize, &'a SidebarRow);

impl MainView {
    fn open_row(
        &mut self,
        item: &SidebarItem,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cursors = [None; 3];
        match item {
            SidebarItem::Head => return,
            SidebarItem::Place(place) => self.go_to(place.clone(), window, cx),
            SidebarItem::Vault {
                standing: VaultStanding::Shown,
                ..
            } => self.go_to(Place::AllItems, window, cx),
            SidebarItem::Vault { path, .. } => {
                let open = self.host.open_vault.clone();
                let path = path.clone();
                let opens = move |_: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    // It ends in this view again, once the vault is another
                    // one.
                    window.defer(cx, move |window, cx| open(path, window, cx));
                };
                self.leave_then(opens, window, cx);
            }
        }
        self.sidebar_pane.update(cx, |_, cx| cx.notify());
        self.back_to_the_list(click, window, cx);
    }

    /// Folds a folder of the middle zone, or unfolds it. Rows come and go
    /// with that: after a click nobody is at one of them with the keys, and
    /// they mean the list again.
    fn fold(
        &mut self,
        folder: &str,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(click, ClickEvent::Mouse(_)) {
            self.cursors[Zone::Middle as usize] = None;
        }
        self.state
            .update(cx, |state, cx| state.toggle_group_expanded(folder, cx));
        self.back_to_the_list(click, window, cx);
    }

    fn move_cursor(&mut self, zone: Zone, to: usize, cx: &mut Context<Self>) {
        self.cursors[zone as usize] = Some(to);
        self.sidebar_pane.update(cx, |_, cx| cx.notify());
    }

    /// What a press on the line of the sync does. `None` while there is
    /// nothing to do but wait.
    fn sync_press(state: SyncState) -> Option<fn(&mut Self, &mut Window, &mut Context<Self>)> {
        Some(match state {
            SyncState::Silent | SyncState::Running => return None,
            SyncState::UpToDate(_) | SyncState::Failed => {
                |_, window, cx| window.dispatch_action(Box::new(SyncNow), cx)
            }
            SyncState::SignInNeeded => {
                |_, window, cx| window.dispatch_action(Box::new(OpenReconnect), cx)
            }
            SyncState::NotSaved => |_, window, cx| window.dispatch_action(Box::new(SaveVault), cx),
            SyncState::DecisionNeeded => |main, _, cx| {
                main.state
                    .update(cx, |state, cx| state.open_overlay(Overlay::Conflict, cx));
            },
        })
    }
}

fn place_row(this: &WeakEntity<MainView>, (at, row): Numbered<'_>, cx: &App) -> PlaceRow {
    let mut drawn = PlaceRow::new(("main-place", at), row.name.clone())
        .depth(row.indent)
        .current(row.current)
        .on_open(on(this, {
            let item = row.item.clone();
            move |main, click, window, cx| main.open_row(&item, click, window, cx)
        }));
    drawn = match &row.item {
        SidebarItem::Place(Place::AllItems) => drawn.glyph(FpIcon::AllEntries),
        SidebarItem::Place(Place::Favorites) => drawn.glyph(FpIcon::Star),
        SidebarItem::Place(Place::RecentlyUsed) => drawn.glyph(FpIcon::Clock),
        SidebarItem::Place(Place::Trash) => drawn.glyph(FpIcon::Trash),
        SidebarItem::Vault { .. } => drawn.vault(VaultMark::own()),
        SidebarItem::Place(_) | SidebarItem::Head => drawn,
    };
    match (row.end, &row.item) {
        (Some(EndSign::ShutChest), _) => drawn.sign(shut_chest(cx), tr!("main.place.vault_locked")),
        (Some(EndSign::Attention), _) => drawn.attention(tr!("main.place.vault_attention")),
        (
            Some(sign @ (EndSign::Folded | EndSign::Unfolded)),
            SidebarItem::Place(Place::Group(folder)),
        ) => drawn.unfolded(
            sign == EndSign::Unfolded,
            on(this, {
                let folder = folder.clone();
                move |main, click, window, cx| main.fold(&folder, click, window, cx)
            }),
        ),
        _ => drawn,
    }
}

fn shut_chest(cx: &App) -> AnyElement {
    glyph(FpIcon::ChestShut, IconSize::Standard16)
        .text_color(cx.ds().colors.ground_text_secondary.hsla)
        .into_any_element()
}

/// The zone `zone` with its rows. The rows under a head are a group.
fn place_zone(
    main: &MainView,
    this: &WeakEntity<MainView>,
    vm: &SidebarVm,
    zone: Zone,
    name: SharedString,
    cx: &App,
) -> PlaceZone {
    let id = match zone {
        Zone::Top => "main-places-top",
        Zone::Middle => "main-places-middle",
        Zone::Foot => "main-places-foot",
    };
    let mut groups: Vec<(Option<SharedString>, Vec<Numbered<'_>>)> = Vec::new();
    for (at, row) in vm
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.zone == zone)
    {
        if row.item == SidebarItem::Head {
            groups.push((Some(row.name.clone()), Vec::new()));
        } else if let Some((_, rows)) = groups.last_mut() {
            rows.push((at, row));
        } else {
            groups.push((None, vec![(at, row)]));
        }
    }
    let rows = || groups.iter().flat_map(|(_, rows)| rows);
    let current = rows().position(|(_, row)| row.current);
    let last = rows().count().saturating_sub(1);
    // A sync can take rows away below the one the keys are on.
    let cursor = main.cursors[zone as usize].or(current).unwrap_or(0);
    let cursor = cursor.min(last);
    let mut drawn = PlaceZone::new(id, name, main.zone_focus[zone as usize].clone())
        .cursor(cursor)
        .on_move({
            let this = this.clone();
            move |to, _, cx| {
                let _ = this.update(cx, |main, cx| main.move_cursor(zone, to, cx));
            }
        });
    for (head, rows) in groups {
        let rows = rows.into_iter().map(|row| place_row(this, row, cx));
        drawn = match head {
            Some(head) => drawn.group(head, rows),
            None => drawn.rows(rows),
        };
    }
    drawn
}

impl Render for SidebarPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        let around = div().size_full();
        let this = self.main.clone();
        let Some(main) = this.upgrade() else {
            return around;
        };
        let main = main.read(cx);
        let Some(vm) = main.vm.sidebar() else {
            return around;
        };
        let zone = |zone, name| place_zone(main, &this, vm, zone, name, cx);
        let colors = cx.ds().colors;
        let chest = Chest::new(("main-lock", 0_u64))
            .inks(colors.ground_text_secondary.hsla, colors.ground_text.hsla);
        let mut bar = Sidebar::new("main-sidebar", tr!("main.region.places"))
            .top(zone(Zone::Top, tr!("main.region.overview")))
            .middle(zone(Zone::Middle, tr!("main.region.folders_and_vaults")).scrolls(&self.scroll))
            .bottom(zone(Zone::Foot, tr!("glossary.trash")))
            .lock(
                Tool::drawn("main-lock", chest, tr!("main.sidebar.lock_all"))
                    .keys("cmd-l")
                    .on_click(on(&this, |main, click: &ClickEvent, window, cx| {
                        let (lock, click) = (main.host.lock.clone(), click.clone());
                        let locks =
                            move |_: &mut MainView,
                                  window: &mut Window,
                                  cx: &mut Context<MainView>| {
                                // Locking takes this view down, so it has to be
                                // over.
                                window.defer(cx, move |window, cx| lock(&click, window, cx));
                            };
                        main.leave_then(locks, window, cx);
                    })),
            );
        if !main.starts() {
            bar = bar.tool(
                Tool::new(
                    "main-hide-sidebar",
                    FpIcon::Sidebar,
                    tr!("main.sidebar.hide"),
                )
                .keys("ctrl-cmd-s")
                .on_click(|_, window, cx| window.dispatch_action(Box::new(MainToggleSidebar), cx)),
            );
        }
        if let Some(words) = &vm.sync_text {
            let mark = match vm.sync {
                SyncState::UpToDate(_) | SyncState::Silent => Mark::UpToDate,
                SyncState::Running => Mark::Running,
                SyncState::SignInNeeded => Mark::SignInNeeded,
                SyncState::DecisionNeeded => Mark::DecisionNeeded,
                SyncState::Failed => Mark::Offline,
                SyncState::NotSaved => Mark::NotSaved,
            };
            let mut line = SyncLine::new("main-sync", mark, words.clone());
            if let Some(press) = MainView::sync_press(vm.sync) {
                line = line.on_click(on(&this, move |main, _: &ClickEvent, window, cx| {
                    press(main, window, cx);
                }));
            }
            bar = bar.sync(line);
        }
        around.child(bar)
    }
}
