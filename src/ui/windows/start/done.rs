//! The last two pages: there is a vault, and how to get at it from anywhere.

use gpui::{Context, SharedString, Window};

use super::StartView;
use crate::app::services::first_start::Shortcut;
use crate::tr;
use crate::ui::ds::components::start::{BigChest, BigKeys, Stage, StartFrame, StartPage, StartRow};
use crate::ui::ds::components::{FerrisMoment, Switch};
use crate::ui::ds::icons::FpIcon;
use crate::ui::vm::settings::Page;
use crate::ui::vm::start as vm;
use crate::ui::windows::{panel, settings};

impl StartView {
    pub(super) fn ready(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let touch_id_later = self.service.read(cx).offers_touch_id_later(cx);
        let is_locked = self.service.read(cx).is_locked(cx);
        let flow = self.flow(cx);
        let Some(page) = vm::ready_page(flow, touch_id_later, is_locked) else {
            return self.welcome(cx);
        };
        let to_vault = self.verb(
            "start-to-vault",
            tr!("start.ready.to_vault"),
            |view, _, cx| view.finish(cx),
            cx,
        );
        // What there is to know about a vault that was here before belongs to
        // what is in it. About a new one it is a thought of its own.
        let (lead, second) = match page.second {
            Some(second) if !self.service.read(cx).made_a_vault() => {
                (format!("{}\n{second}", page.text).into(), page.locked)
            }
            second => (page.text, second.or(page.locked)),
        };
        let sheet = StartPage::new(page.title)
            .under_ferris()
            .lead(lead)
            .strong(&page.strong)
            .second(second)
            .action(self.main_action(tr!("start.ready.goes_on"), window, cx))
            .other(to_vault);
        StartFrame::new(Stage::Glad, sheet).scene(FerrisMoment::glad("start-glad"))
    }

    pub(super) fn reach(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let shortcut = self.service.read(cx).shortcut(cx);
        let has_icon = self.service.read(cx).has_menu_bar_icon(cx);
        let page = vm::reach_page(&shortcut, has_icon);
        let (title, lead) = match page.works_everywhere {
            Some(works) => (page.said, works),
            None => (tr!("start.reach.title"), page.said),
        };
        let show = self.verb(
            "start-menu-bar",
            tr!("start.sheet.show"),
            // What the click on the chest does. Its window cannot open while
            // this one is drawn or takes a click.
            |_, _, cx| cx.defer(panel::toggle),
            cx,
        );
        let menu_bar = (page.menu_bar).map(|does| {
            StartRow::verb(FpIcon::Shell, tr!("start.reach.menu_bar.title"), does, show)
        });
        let sheet = StartPage::new(title).lead(lead).children(menu_bar);
        let sheet = if self.service.read(cx).can_open_at_login() {
            let on = self.flow(cx).opens_at_login();
            sheet.child(StartRow::switch(
                FpIcon::Mac,
                tr!("app_settings.login.name"),
                tr!("start.reach.login.text"),
                Switch::new("start-login", tr!("app_settings.login.name"))
                    .checked(on)
                    .on_change(cx.listener(|view, on: &bool, _, cx| {
                        let on = *on;
                        view.act(cx, |flow| flow.set_opens_at_login(on));
                    })),
            ))
        } else {
            sheet
        };
        let sheet = sheet.action(self.main_action(tr!("start.reach.to_my_vault"), window, cx));
        let sheet = if matches!(shortcut, Shortcut::NotSetUp | Shortcut::Off) {
            // The one that is set there can be tried on this page.
            sheet.other(self.verb(
                "start-other-shortcut",
                tr!("start.reach.other_shortcut"),
                |_, _, cx| settings::open(Some(settings::Place::App(Page::Quick)), cx),
                cx,
            ))
        } else {
            sheet
        };
        match big_keys(&shortcut) {
            Some(keys) => StartFrame::new(Stage::Keys, sheet).scene(keys),
            None if has_icon => StartFrame::new(Stage::Keys, sheet).scene(BigChest),
            // There is nothing to show on the ground.
            None => StartFrame::new(Stage::Low, sheet),
        }
    }
}

/// The keys of the shortcut as large ones, if there is one.
fn big_keys(shortcut: &Shortcut) -> Option<BigKeys> {
    match shortcut {
        Shortcut::Ready {
            held,
            key,
            signs,
            worked,
        } => {
            // The signs stand in the order of the names, and the key is last.
            let mut signs = signs.chars();
            let keys = (held.iter())
                .map(|name| {
                    let sign = signs
                        .next()
                        .map(|sign| SharedString::from(sign.to_string()));
                    (sign, SharedString::from(name.clone()))
                })
                .chain([(None, SharedString::from(key.clone()))]);
            let says = (held.iter().map(String::as_str))
                .chain([key.as_str()])
                .collect::<Vec<_>>()
                .join(", ");
            Some(BigKeys::new(says, keys).worked(*worked))
        }
        Shortcut::NotSetUp | Shortcut::Off => None,
    }
}
