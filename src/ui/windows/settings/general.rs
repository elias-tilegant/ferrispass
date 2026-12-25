//! General: the look, opening at login, updates, and the command for Terminal.

use gpui::{App, Context, ElementId, ParentElement as _, Styled as _, Window, div};

use super::{SettingsView, sorted, takes, words};
use crate::app::actions::RestartToUpdate;
use crate::app::services::settings::SettingsStore;
use crate::app::services::{system_state, terminal_command};
use crate::news::About;
use crate::platform::login_item;
use crate::ui::ds;
use crate::ui::ds::components::main_window::{QuietVerb, VerbTone};
use crate::ui::ds::components::settings::{
    LookPicker, Meter, OptionGroup, OptionPage, OptionRow, Segments, Toggle,
};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::settings::general::{self, Facts, UpdateAction, Updates};
use crate::ui::vm::settings::{Group, Page, Switch};
use crate::ui::windows::news;
use crate::update::UpdateStatus;

/// The new look, or the new size of the text, in every window at once.
pub(super) fn redraw(cx: &mut App) {
    let settings = SettingsStore::handle(cx).read(cx).get();
    let (theme, text_size) = (settings.theme, settings.text_size);
    ds::apply_choice(theme, text_size, None, cx);
}

/// An option that is on or off.
pub(super) fn switch_row(
    id: &'static str,
    switch: &Switch,
    flip: impl Fn(bool, &mut App) + 'static,
) -> OptionRow {
    let (about, notes) = sorted(id, std::slice::from_ref(&switch.about));
    let toggle = Toggle::new((ElementId::from(id), "switch"), switch.on)
        .on_flip(move |on, _, cx| flip(on, cx));
    let row = OptionRow::new(id, switch.name.clone())
        .about(about)
        .control(toggle);
    notes.into_iter().fold(row, OptionRow::under)
}

impl SettingsView {
    pub(super) fn general(&mut self, cx: &mut Context<Self>) -> OptionPage {
        let page = Facts::read(&self.state, cx).page();
        let group = |id: &'static str, group: Group| OptionGroup::new(id, group.head());

        let (looks, chosen) = words(&page.look.choices);
        let looks: [_; 3] = looks.try_into().expect("three looks");
        let looks = LookPicker::new("look", page.look.name, looks, chosen).on_choose(takes(
            &page.look.choices,
            |theme, cx| {
                general::choose_theme(theme, cx);
                redraw(cx);
            },
        ));
        let (sizes, chosen) = words(&page.text_size.choices);
        let sizes = Segments::new("text-size-choices", sizes, chosen).on_choose(takes(
            &page.text_size.choices,
            |size, cx| {
                general::choose_text_size(size, cx);
                redraw(cx);
            },
        ));
        let (lists, chosen) = words(&page.list.choices);
        let lists = Segments::new("list-choices", lists, chosen)
            .on_choose(takes(&page.list.choices, general::choose_list));
        let look = group("look-group", Group::Look)
            .part(looks)
            .row(
                OptionRow::new("text-size", page.text_size.name)
                    .about(page.text_size.about.unwrap_or_default())
                    .control(sizes),
            )
            .row(
                OptionRow::new("list", page.list.name)
                    .about(page.list.about.unwrap_or_default())
                    .control(lists),
            );

        let start = page.login.map(|login| {
            let mut row = switch_row("login", &login.switch, system_state::set_login_item);
            if let Some(label) = login.settings {
                let verb = QuietVerb::new("login-settings", label)
                    .leads_out()
                    .tone(VerbTone::Primary)
                    .on_click(|_, _, _| login_item::open_system_settings());
                // The surface under the pointer reaches over the axis.
                let verb = div().flex().ml(u(-dimension::SPACE_8)).child(verb);
                row = row.under(verb.pt(u(dimension::SPACE_4)));
            }
            group("start-group", Group::Start).row(row)
        });

        let updates = group("updates-group", Group::Updates)
            .row(Self::updates(page.updates, cx))
            .row(switch_row(
                "look-at-launch",
                &page.look_at_launch,
                general::switch_look_at_launch,
            ));

        let terminal = page.command.map(|command| {
            let (about, notes) = sorted("command", std::slice::from_ref(&command.about));
            let row = OptionRow::new("command", command.name)
                .file(command.command)
                .about(about);
            let row = if command.busy {
                row.doing(command.remove)
            } else {
                let remove = QuietVerb::new("command-remove", command.remove);
                row.quieter(remove.on_click(|_, _, cx| terminal_command::remove(cx)))
            };
            let row = notes.into_iter().fold(row, OptionRow::under);
            group("terminal-group", Group::Terminal).row(row)
        });

        [Some(look), start, Some(updates), terminal]
            .into_iter()
            .flatten()
            .fold(self.page(Page::General.title()), OptionPage::group)
    }

    /// The version, or how far the next one is.
    fn updates(updates: Updates, cx: &mut Context<Self>) -> OptionRow {
        let (about, notes) = sorted("updates", std::slice::from_ref(&updates.about));
        let mut row = OptionRow::new("updates", updates.name.clone()).about(about);
        if let Some(doing) = updates.doing {
            row = row.doing(doing);
        }
        for (action, label) in updates.buttons {
            let verb = QuietVerb::new(("update", action as usize), label).on_click(
                cx.listener(move |view, _, window, cx| view.run_update(action, window, cx)),
            );
            row = match action {
                UpdateAction::WhatsNew => row.quieter(verb),
                _ => row.verb(verb),
            };
        }
        let row = notes.into_iter().fold(row, OptionRow::under);
        match updates.progress {
            Some(done) => row.under(Meter::new(done)),
            None => row,
        }
    }

    fn run_update(&mut self, action: UpdateAction, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        match action {
            UpdateAction::Look => state.update(cx, |state, cx| state.start_update_check(cx)),
            UpdateAction::Install => state.update(cx, |state, cx| state.install_update(cx)),
            UpdateAction::Again => state.update(cx, |state, cx| state.try_update_again(cx)),
            UpdateAction::Restart => window.dispatch_action(Box::new(RestartToUpdate), cx),
            // The page is one of the main window.
            UpdateAction::WhatsNew => {
                if let UpdateStatus::Available(info) = state.read(cx).update_status() {
                    let about = About::Update(Box::new(info.clone()));
                    news::show(about, cx);
                }
            }
        }
    }
}
