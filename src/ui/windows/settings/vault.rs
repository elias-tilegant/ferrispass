//! The page of one vault. What its buttons are called and where they stand
//! comes from the model; this is what they do.

use std::path::Path;

use gpui::{App, Context, Entity, ParentElement as _, Styled as _, Window, div};

use super::steps::Step;
use super::{Place, SettingsView, Stop, sorted, with_the_vault_shown};
use crate::app::AppState;
use crate::app::actions::OpenConnect;
use crate::app::read::VaultStanding;
use crate::app::services::{emergency_sheet, menubar};
use crate::platform::finder;
use crate::tr;
use crate::ui::ds::components::main_window::{QuietVerb, VaultMark};
use crate::ui::ds::components::settings::{
    OptionGroup, OptionPage, OptionRow, Pick, Question, RowSign, RowText,
};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::settings::vault::{self, Act, Facts, Often, Row, Section, Sign};

/// The one that says how often other devices are asked.
fn often_row(often: Often) -> OptionRow {
    let chosen = often.choices.iter().position(|choice| choice.current);
    let labels = often.choices.iter().map(|choice| choice.name.clone());
    let labels: Vec<_> = labels.collect();
    let seconds: Vec<_> = often.choices.iter().map(|choice| choice.seconds).collect();
    let pick = Pick::new("often-pick", labels, chosen.unwrap_or_default())
        .name(often.label)
        .on_choose(move |at, _, cx| {
            if let Some(seconds) = seconds.get(at) {
                vault::set_often(*seconds, cx);
            }
        });
    OptionRow::new("often", often.name)
        .about(often.about.unwrap_or_default())
        .control(pick)
}

/// Whether the vault at `path` is the one the main window shows.
fn is_in_front(state: &Entity<AppState>, path: &Path, cx: &App) -> bool {
    let vaults = state.read(cx).known_vaults();
    let mut shown = vaults
        .iter()
        .filter(|vault| vault.standing == VaultStanding::Shown);
    shown.any(|vault| vault.path == path)
}

impl SettingsView {
    pub(super) fn vault_page(&mut self, window: &Window, cx: &mut Context<Self>) -> OptionPage {
        let facts = self.vault(cx).expect("the page of a vault");
        let page = facts.page();
        let mut drawn = self
            .page(page.name)
            .under(Some(VaultMark::own()), page.state);
        let mut group = |id: &'static str, label, rows: Vec<OptionRow>| {
            if rows.is_empty() {
                return;
            }
            let group = OptionGroup::new(id, label);
            let page = std::mem::replace(&mut drawn, OptionPage::new("", "", &Default::default()));
            drawn = page.group(rows.into_iter().fold(group, OptionGroup::row));
        };
        let mut row = |id, row: &Row| self.vault_row(id, row, &facts, window, cx);
        let of = |rows: [Option<OptionRow>; 2]| rows.into_iter().flatten().collect::<Vec<_>>();
        let locked = page.unlock.map(|it| row("vault-locked", &it));
        let password = page.password.map(|it| row("vault-password", &it));
        let key_file = page.key_file.map(|it| row("vault-key-file", &it));
        let sync = page.sync.map(|it| row("vault-sync", &it));
        let file = row("vault-file", &page.file);
        let icons = page.icons.map(|it| row("vault-icons", &it));
        let end = row("vault-end", &page.end);
        group("vault-group", Section::Vault.label(), of([locked, None]));
        group(
            "password-group",
            Section::Password.label(),
            of([password, key_file]),
        );
        group(
            "sync-group",
            Section::Sync.label(),
            of([sync, page.often.map(often_row)]),
        );
        group("file-group", Section::File.label(), vec![file]);
        group("icons-group", Section::Icons.label(), of([icons, None]));
        // It speaks for itself.
        group("end-group", Default::default(), vec![end]);
        drawn
    }

    fn vault_row(
        &mut self,
        id: &'static str,
        row: &Row,
        facts: &Facts,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> OptionRow {
        let step = self.step.clone();
        let unfolds = step.filter(|step| {
            let stop = step.stop();
            row.acts.iter().any(|act| stop == Stop::Act(*act))
        });
        let (about, notes) = sorted(id, row.result.as_slice());
        // A question says all of it again.
        let asks = matches!(unfolds, Some(Step::Cost | Step::Disconnect | Step::Remove));
        let says = row.about.clone().filter(|_| !asks).unwrap_or_default();
        let mut drawn = OptionRow::new(id, row.name.clone()).about(says);
        drawn = match row.sign {
            Sign::None => drawn,
            Sign::Good => drawn.sign(RowSign::Good),
            Sign::Decision => drawn.sign(RowSign::Decision),
            Sign::Attention => drawn.sign(RowSign::Attention),
        };
        if let Some(file) = &row.file {
            drawn = drawn.file(file.clone());
        }
        for act in &row.acts {
            // What is asked has its own answers. The question about the cost
            // is about one of the two buttons only.
            let hides = match &unfolds {
                None => false,
                Some(Step::Cost) => *act == Act::LookAtCost,
                Some(_) => true,
            };
            if hides {
                continue;
            }
            let act = *act;
            let verb = QuietVerb::new(("vault-act", act as usize), act.label())
                .focus_handle(self.stop(Stop::Act(act), cx))
                .on_click(cx.listener(move |view, _, window, cx| view.run(act, window, cx)));
            drawn = match act {
                Act::Disconnect | Act::Remove => drawn.quieter(verb),
                _ => drawn.verb(verb),
            };
        }
        if !about.is_empty() {
            // How it goes, without a sign.
            let text = RowText::new((id, 100usize), about);
            drawn = drawn.under(div().pt(u(dimension::SPACE_6)).child(text));
        }
        drawn = notes.into_iter().fold(drawn, OptionRow::under);
        let refusals = row
            .acts
            .iter()
            .filter_map(|act| self.refusal(&Stop::Act(*act)));
        drawn = refusals.fold(drawn, OptionRow::under);
        let Some(step) = unfolds else {
            return drawn;
        };
        let drawn = drawn.stays_in_view(&self.scroll);
        match step {
            Step::NewPassword => drawn.under(self.new_password_step(window, cx)),
            Step::Cost => match self.cost_question(facts, cx) {
                Some(question) => drawn.under(question),
                None => drawn,
            },
            Step::Disconnect => match facts.disconnect() {
                Some(question) => drawn.under(self.question(question, cx, |view, window, cx| {
                    view.disconnect(window, cx);
                })),
                None => drawn,
            },
            Step::Remove => drawn.under(self.question(facts.remove(), cx, |view, window, cx| {
                view.remove(window, cx);
            })),
            Step::TouchId(_) | Step::Order { .. } => drawn,
        }
    }

    fn question(
        &self,
        asks: vault::Question,
        cx: &mut Context<Self>,
        answer: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Question {
        Question::new("vault-asks", &self.asks, asks.says)
            .verb(
                asks.verb,
                cx.listener(move |view, _, window, cx| answer(view, window, cx)),
            )
            .cancel(
                tr!("common.cancel"),
                cx.listener(|view, _, window, cx| view.back(window, cx)),
            )
    }

    /// Both answers change something, and the safe one is the prominent one.
    /// Escape leaves the question where it is.
    fn cost_question(&self, facts: &Facts, cx: &mut Context<Self>) -> Option<Question> {
        let asks = facts.cost()?;
        let leave = cx.listener(|view, _, window, cx| {
            let path = view.vault_path();
            view.back(window, cx);
            view.state
                .update(cx, |state, cx| state.put_off_cost(&path, cx));
        });
        let accept = cx.listener(|view, _, window, cx| {
            let path = view.vault_path();
            view.back(window, cx);
            view.state
                .update(cx, |state, cx| state.accept_cost(&path, cx));
        });
        Some(
            Question::new("vault-asks", &self.asks, asks.says)
                .compare(asks.compare)
                .more(asks.advice)
                .verb(asks.leave, leave)
                .other(asks.accept, accept),
        )
    }

    fn disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.vault_path();
        self.back(window, cx);
        let done = self
            .state
            .update(cx, |state, cx| state.disconnect_sync_for(&path, cx));
        if done.is_err() {
            self.refused = Some((Stop::Act(Act::Disconnect), vault::another_connects()));
        }
        cx.notify();
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.vault_path();
        self.back(window, cx);
        let done = self
            .state
            .update(cx, |state, cx| state.remove_vault(&path, cx));
        if let Err(why) = done {
            self.refused = Some((Stop::Act(Act::Remove), vault::not_removed(why)));
        }
        cx.notify();
    }

    pub(super) fn run(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.vault_path();
        let state = self.state.clone();
        self.refused = None;
        cx.notify();
        match act {
            Act::ChangePassword => self.unfold(Step::NewPassword, window, cx),
            Act::LookAtCost => self.unfold(Step::Cost, window, cx),
            Act::Disconnect => self.unfold(Step::Disconnect, window, cx),
            Act::Remove => self.unfold(Step::Remove, window, cx),
            Act::PrintSheet => {
                let sheet = emergency_sheet::for_vault(&path);
                emergency_sheet::print(&sheet, cx).detach();
            }
            Act::ShowFile => finder::show(&path, cx),
            Act::ShowKeyFile => {
                let facts = self.vault(cx);
                let open = facts.as_ref().and_then(|facts| facts.open.as_ref());
                if let Some(key_file) = open.and_then(|open| open.key_file.as_deref()) {
                    finder::show(key_file, cx);
                }
            }
            Act::SyncNow => state.update(cx, |state, cx| state.sync_now_for_path(&path, cx)),
            Act::Unlock => with_the_vault_shown(&path, cx, |_| {}),
            Act::SetUpSync => {
                with_the_vault_shown(&path, cx, |cx| menubar::dispatch(OpenConnect, cx));
            }
            Act::SignIn => with_the_vault_shown(&path, cx, move |cx| {
                state.update(cx, |state, cx| state.start_sharepoint_reconnect(cx));
            }),
            Act::LookAtVersions => {
                let vault = path.clone();
                with_the_vault_shown(&path, cx, move |cx| {
                    state.update(cx, |state, cx| state.sync_now_for_path(&vault, cx));
                });
            }
            // The one in front stays there, and nobody has to look at it.
            Act::GetIcons if is_in_front(&state, &path, cx) => {
                state.update(cx, |state, cx| state.start_favicon_download(cx));
            }
            Act::GetIcons => with_the_vault_shown(&path, cx, move |cx| {
                state.update(cx, |state, cx| state.start_favicon_download(cx));
            }),
        }
    }

    fn vault_path(&self) -> std::path::PathBuf {
        match &self.place {
            Place::Vault(path) => path.clone(),
            Place::App(_) => Default::default(),
        }
    }
}
