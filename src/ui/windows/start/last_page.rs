//! What the last page needs from the settings: the shortcut for Quick Access,
//! which somebody can try right there, and the login item.

use std::rc::Rc;

use gpui::App;

use crate::app::services::first_start::{LastPage, Shortcut};
use crate::app::services::hotkeys::{self, Shortcut as Which};
use crate::app::services::settings::SettingsStore;
use crate::app::services::shortcuts::Field;
use crate::app::services::{shortcuts, system_state};
use crate::platform::login_item;

struct FromTheSettings;

pub(super) fn from_the_settings() -> Rc<dyn LastPage> {
    Rc::new(FromTheSettings)
}

impl LastPage for FromTheSettings {
    fn shortcut(&self, cx: &App) -> Shortcut {
        let field = shortcuts::field(Which::QuickAccess, cx);
        match field.in_force() {
            None if matches!(field, Field::NotSetUp(_) | Field::SameAsOther(_)) => {
                Shortcut::NotSetUp
            }
            None => Shortcut::Off,
            Some(combo) => Shortcut::Ready {
                held: combo.held_names(),
                key: combo.key_name().to_string(),
                signs: combo.text().to_string(),
                worked: field.has_worked(),
            },
        }
    }

    fn has_menu_bar_icon(&self, cx: &App) -> bool {
        SettingsStore::shared(cx).is_none_or(|settings| settings.menu_bar_item)
    }

    fn on_page(&self, shown: bool, cx: &mut App) {
        if shown {
            // The main window has not been there yet, which does this
            // otherwise.
            hotkeys::follow_the_settings(cx);
            shortcuts::ask_to_try(Which::QuickAccess, cx);
        } else {
            shortcuts::asks_no_more(cx);
        }
    }

    fn can_open_at_login(&self) -> bool {
        login_item::is_available()
    }

    fn open_at_login(&self, on: bool, cx: &mut App) {
        system_state::set_login_item(on, cx);
    }
}
