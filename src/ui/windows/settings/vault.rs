//! The page of one vault. What its buttons are called and where they stand
//! comes from the model; this is what they do.

use std::path::{Path, PathBuf};

use gpui::{App, ClickEvent, Context, Entity, ParentElement as _, Styled as _, Window, div};

use super::steps::Step;
use super::{Place, Refused, SettingsView, Stop, sorted, with_the_vault_shown};
use crate::app::AppState;
use crate::app::read::VaultStanding;
use crate::app::services::emergency_sheet;
use crate::platform::finder;
use crate::tr;
use crate::ui::ds::components::main_window::{QuietVerb, VaultMark};
use crate::ui::ds::components::settings::{
    OptionGroup, OptionPage, OptionRow, Pick, Question, RowSign, RowText,
};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::settings::vault::{self, Act, Facts, Often, Row, Section, Sign};
use crate::ui::windows::connect::{self, About};

/// The one that says how often other devices are asked.
fn often_row(
    often: Often,
    choose: impl Fn(Option<u64>, &mut Window, &mut App) + 'static,
) -> OptionRow {
    let chosen = often.choices.iter().position(|choice| choice.current);
    let labels = often.choices.iter().map(|choice| choice.name.clone());
    let labels: Vec<_> = labels.collect();
    let seconds: Vec<_> = often.choices.iter().map(|choice| choice.seconds).collect();
    let pick = Pick::new("often-pick", labels, chosen.unwrap_or_default())
        .name(often.label)
        .on_choose(move |at, window, cx| {
            if let Some(seconds) = seconds.get(at) {
                choose(*seconds, window, cx);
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
        let is_shared = self.state.read(cx).others_get_to_it(&facts.path);
        let mut drawn = self
            .page(page.name)
            .under(Some(VaultMark::of_vault(is_shared)), page.state);
        let mut group = |id: &'static str, label, rows: Vec<OptionRow>| {
            if rows.is_empty() {
                return;
            }
            let group = OptionGroup::new(id, label);
            let page = std::mem::replace(&mut drawn, OptionPage::new("", "", &Default::default()));
            drawn = page.group(rows.into_iter().fold(group, OptionGroup::row));
        };
        let mut row = |id, row: &Row| self.vault_row(id, row, &facts, window, cx);
        let of = |rows: Vec<Option<OptionRow>>| rows.into_iter().flatten().collect::<Vec<_>>();
        let locked = page.unlock.map(|it| row("vault-locked", &it));
        let password = page.password.map(|it| row("vault-password", &it));
        let sheet = page.sheet.map(|it| row("vault-sheet", &it));
        let key_file = page.key_file.map(|it| row("vault-key-file", &it));
        let sync = page.sync.map(|it| row("vault-sync", &it));
        let file = row("vault-file", &page.file);
        let icons = page.icons.map(|it| row("vault-icons", &it));
        let end = row("vault-end", &page.end);
        let elsewhere = page.elsewhere.map(|it| row("vault-elsewhere", &it));
        let set_often = self.elsewhere(cx, |seconds, _, cx| vault::set_often(seconds, cx));
        let often = page.often.map(|often| often_row(often, set_often));
        group("vault-group", Section::Vault.label(), of(vec![locked]));
        group(
            "password-group",
            Section::Password.label(),
            of(vec![password, sheet, key_file]),
        );
        let rows = of(vec![sync, often, elsewhere]);
        group("sync-group", Section::Sync.label(), rows);
        group("file-group", Section::File.label(), vec![file]);
        group("icons-group", Section::Icons.label(), of(vec![icons]));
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
        let asks = matches!(
            unfolds,
            Some(Step::Cost(_) | Step::Disconnect(_) | Step::Remove(_))
        );
        let says = row.about.clone().filter(|_| !asks).unwrap_or_default();
        // A verb can go while its work runs, or while its question is there.
        let mut drawn = OptionRow::new(id, row.name.clone()).has_verbs().about(says);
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
                Some(Step::Cost(_)) => *act == Act::LookAtCost,
                Some(_) => true,
            };
            if hides {
                continue;
            }
            let act = *act;
            let path = facts.path.clone();
            let verb = QuietVerb::new(("vault-act", act as usize), act.label())
                .focus_handle(self.stop(Stop::Act(act), cx))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.run(act, &path, window, cx);
                }));
            drawn = drawn.verb(verb);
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
            Step::NewPassword(_) => drawn.under(self.new_password_step(window, cx)),
            Step::Cost(path) => match self.cost_question(facts, path, cx) {
                Some(question) => drawn.under(question),
                None => drawn,
            },
            Step::Disconnect(path) => match facts.disconnect() {
                Some(asks) => drawn.under(self.question(asks, cx, move |view, window, cx| {
                    view.disconnect(&path, window, cx);
                })),
                None => drawn,
            },
            Step::Remove(path) => {
                drawn.under(self.question(facts.remove(), cx, move |view, window, cx| {
                    view.remove(&path, window, cx);
                }))
            }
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
    fn cost_question(
        &self,
        facts: &Facts,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Option<Question> {
        let asks = facts.cost()?;
        let answer = |then: fn(&mut AppState, &Path, &mut Context<AppState>)| {
            let path = path.clone();
            cx.listener(move |view, _: &ClickEvent, window, cx| {
                if view.is_answered(&Step::Cost(path.clone()), window, cx) {
                    view.state.update(cx, |state, cx| then(state, &path, cx));
                }
            })
        };
        let leave = answer(AppState::put_off_cost);
        let accept = answer(AppState::accept_cost);
        Some(
            Question::new("vault-asks", &self.asks, asks.says)
                .compare(asks.compare)
                .more(asks.advice)
                .verb(asks.leave, leave)
                .other(asks.accept, accept),
        )
    }

    fn disconnect(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_answered(&Step::Disconnect(path.to_path_buf()), window, cx) {
            return;
        }
        let done = self
            .state
            .update(cx, |state, cx| state.disconnect_sync_for(path, cx));
        if done.is_err() {
            self.refused = Some(Refused::Disconnect);
        }
        cx.notify();
    }

    fn remove(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_answered(&Step::Remove(path.to_path_buf()), window, cx) {
            return;
        }
        let done = self
            .state
            .update(cx, |state, cx| state.remove_vault(path, cx));
        if let Err(why) = done {
            self.refused = Some(Refused::Remove(path.to_path_buf(), why));
        }
        cx.notify();
    }

    /// What the button for `act` does on the page of the vault at `path`, if
    /// that is still the page.
    pub(super) fn run(
        &mut self,
        act: Act,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let vault = path.to_path_buf();
        if self.place != Place::Vault(vault.clone()) {
            return;
        }
        let state = self.state.clone();
        self.put_passwords_away(window, cx);
        self.refused = None;
        cx.notify();
        match act {
            Act::ChangePassword => self.unfold(Step::NewPassword(vault), window, cx),
            Act::LookAtCost => self.unfold(Step::Cost(vault), window, cx),
            Act::Disconnect => self.unfold(Step::Disconnect(vault), window, cx),
            Act::Remove => self.unfold(Step::Remove(vault), window, cx),
            Act::PrintSheet => {
                self.print_sheet(path, window, cx);
            }
            Act::ShowFile => finder::show(path, cx),
            Act::ShowKeyFile => {
                let facts = self.vault(cx);
                let open = facts.as_ref().and_then(|facts| facts.open.as_ref());
                if let Some(key_file) = open.and_then(|open| open.key_file.as_deref()) {
                    finder::show(key_file, cx);
                }
            }
            Act::SyncNow => state.update(cx, |state, cx| state.sync_now_for_path(path, cx)),
            Act::Unlock => with_the_vault_shown(path, cx, |_| {}),
            Act::SetUpSync | Act::ShowTheWindow => connect::open(About::Copy, vault, cx),
            Act::SignIn => connect::open(About::SignInAgain, vault, cx),
            Act::HowElsewhere => connect::open(About::Elsewhere, vault, cx),
            Act::LookAtVersions => {
                with_the_vault_shown(path, cx, move |cx| {
                    state.update(cx, |state, cx| {
                        if !state.show_differences(&vault, cx) {
                            state.sync_now_for_path(&vault, cx);
                        }
                    });
                });
            }
            // The one in front stays there, and nobody has to look at it.
            Act::GetIcons if is_in_front(&state, path, cx) => {
                state.update(cx, |state, cx| state.start_favicon_download(cx));
            }
            Act::GetIcons => with_the_vault_shown(path, cx, move |cx| {
                state.update(cx, |state, cx| state.start_favicon_download(cx));
            }),
        }
    }

    /// Opens the print dialog for the sheet of the vault at `path`, one at a
    /// time. Nobody wants it any more once the page has gone or a lock came.
    fn print_sheet(&mut self, path: &Path, window: &Window, cx: &mut Context<Self>) {
        if self.prints {
            return;
        }
        self.prints = true;
        let this = cx.weak_entity();
        let is_wanted = move |cx: &App| this.upgrade().is_some_and(|this| this.read(cx).prints);
        let sheet = emergency_sheet::for_vault(path);
        let printed = emergency_sheet::print(&sheet, window.window_handle(), is_wanted, cx);
        cx.spawn(async move |this, cx| {
            printed.await;
            let _ = this.update(cx, |view, _| view.prints = false);
        })
        .detach();
    }
}
