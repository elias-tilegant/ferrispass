//! The pages: those of the app, then one for each vault.

use std::path::Path;
use std::sync::Arc;

use gpui::{App, Context, ElementId, Styled as _};

use super::{Place, SettingsView};
use crate::app::read::{KnownVault, VaultStanding};
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{PlaceRow, PlaceZone, Sidebar, VaultMark};
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::vm::main::sort_by_name;
use crate::ui::vm::settings::Page;

impl SettingsView {
    /// The vaults, in the order of the main window.
    fn vaults(&self, cx: &App) -> Vec<KnownVault> {
        let mut vaults = self.state.read(cx).known_vaults();
        sort_by_name(&mut vaults, |vault| &vault.path);
        vaults
    }

    /// Every page, in the order of the sidebar and of ⌘1 to ⌘9.
    pub(super) fn places(&self, cx: &App) -> Vec<Place> {
        let vaults = self.vaults(cx).into_iter();
        let vaults = vaults.map(|vault| Place::Vault(vault.path));
        Page::ALL
            .map(Place::App)
            .into_iter()
            .chain(vaults)
            .collect()
    }

    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> Sidebar {
        let colors = cx.ds().colors;
        let row = |id: ElementId, name, place: Place| {
            PlaceRow::new(id, name)
                .current(self.place == place)
                .on_open(cx.listener(move |view, _, window, cx| {
                    view.go_to(place.clone(), window, cx);
                }))
        };
        let apps = Page::ALL.map(|page| {
            let icon = match page {
                Page::General => FpIcon::Sliders,
                Page::Locking => FpIcon::ChestShut,
                Page::Quick => FpIcon::Keyboard,
            };
            let id = ("settings-page", page as usize);
            row(id.into(), page.title(), Place::App(page)).glyph(icon)
        });
        let state = self.state.read(cx);
        let vaults = self.vaults(cx).into_iter();
        let vaults: Vec<PlaceRow> = vaults
            .map(|vault| {
                let name = state.name_in_the_list(&vault.path);
                let id = ElementId::from(Arc::<Path>::from(vault.path.as_path()));
                let place = Place::Vault(vault.path);
                let ink = if self.place == place {
                    colors.ground_selected_glyph
                } else {
                    colors.ground_text_secondary
                };
                let row = row(id, name, place);
                let row = match vault.shared {
                    true => row.shared_vault(tr!("main.place.vault_shared")),
                    false => row.vault(VaultMark::own()),
                };
                if vault.standing != VaultStanding::Locked {
                    return row;
                }
                let chest = glyph(FpIcon::ChestShut, IconSize::Standard16).text_color(ink.hsla);
                row.sign(chest, tr!("main.place.vault_locked"))
            })
            .collect();
        let places = self.places(cx);
        let cursor = places.iter().position(|place| *place == self.place);
        let this = cx.weak_entity();
        let name = tr!("action.settings.label");
        let zone = PlaceZone::new("settings-places", name.clone(), self.places_focus.clone())
            .first()
            .rows(apps)
            .group(tr!("main.place.vaults"), vaults)
            .cursor(cursor.unwrap_or_default())
            .scrolls(&self.places_scroll)
            // The page follows the keys.
            .on_move(move |to, window, cx| {
                if let Some(place) = places.get(to) {
                    let _ = this.update(cx, |view, cx| view.go_to(place.clone(), window, cx));
                }
            });
        Sidebar::new("settings-sidebar", name).middle(zone)
    }
}
