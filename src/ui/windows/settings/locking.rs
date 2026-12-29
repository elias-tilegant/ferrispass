//! Locking and copying: Touch ID for each vault, when FerrisPass locks, and
//! how long what it copied stays.

use std::path::Path;
use std::sync::Arc;

use gpui::{App, Context, ElementId, ParentElement as _, SharedString, Styled as _, Window, div};

use super::steps::Step;
use super::{SettingsView, Stop, takes, words};
use crate::tr;
use crate::ui::ds::components::main_window::{QuietVerb, VaultMark};
use crate::ui::ds::components::settings::{
    OptionGroup, OptionPage, OptionRow, Pick, PickSentence, RowSign, RowText, Toggle,
};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::settings::locking::{self, Delay, Facts, Lock, LockWord};
use crate::ui::vm::settings::touch_id::{self, TouchId};
use crate::ui::vm::settings::{Group, Page, Part};

/// A sentence with words to choose in it, and what it says as a whole.
fn sentence<W: Copy>(
    parts: &[Part<W>],
    mut pick: impl FnMut(W) -> Pick,
) -> (SharedString, PickSentence) {
    let mut says: Vec<&str> = Vec::new();
    let mut drawn = PickSentence::new();
    for part in parts {
        match part {
            Part::Text(words) => {
                says.push(words);
                drawn = drawn.words(words.clone());
            }
            Part::Button(word, shown) => {
                says.push(shown);
                drawn = drawn.pick(pick(*word));
            }
        }
    }
    (says.join(" ").into(), drawn)
}

/// How long until something is deleted. The time stands at the end of the row
/// if it ends the sentence, as in most languages it does.
fn delay_row(
    id: &'static str,
    delay: &Delay,
    choose: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> OptionRow {
    let (times, chosen) = words(&delay.times);
    let pick = Pick::new((ElementId::from(id), "time"), times, chosen)
        .name(delay.label.clone())
        .on_choose(choose);
    if let [Part::Text(name), Part::Button(..)] = &delay.sentence[..] {
        return OptionRow::new(id, name.clone())
            .about(delay.about.clone())
            .control(pick);
    }
    let mut pick = Some(pick);
    let (says, drawn) = sentence(&delay.sentence, |()| {
        pick.take().expect("one time in the sentence")
    });
    OptionRow::sentence(id, says, drawn).about(delay.about.clone())
}

impl SettingsView {
    fn lock_row(&self, lock: &Lock, cx: &Context<Self>) -> OptionRow {
        let (says, drawn) = sentence(&lock.sentence, |word| match word {
            LockWord::Time => {
                let (times, chosen) = words(&lock.times);
                let choose = takes(&lock.times, locking::choose_lock_time);
                Pick::new("lock-time", times, chosen)
                    .name(lock.time_label.clone())
                    .on_choose(self.elsewhere(cx, choose))
            }
            LockWord::Place => {
                let (places, chosen) = words(&lock.places);
                let choose = takes(&lock.places, locking::choose_lock_place);
                Pick::new("lock-place", places, chosen)
                    .name(lock.place_label.clone())
                    .on_choose(self.elsewhere(cx, choose))
            }
        });
        let at_once = RowText::new("lock-at-once", lock.at_once.clone());
        OptionRow::sentence("lock", says, drawn)
            .about(lock.about.clone())
            .under(div().pt(u(dimension::SPACE_6)).child(at_once))
    }

    pub(super) fn locking(&mut self, window: &mut Window, cx: &mut Context<Self>) -> OptionPage {
        let page = Facts::read(&self.state, cx).page();
        let touch_id = self.touch_id(cx).group();
        let touch_id = touch_id.map(|group| self.touch_id_group(group, window, cx));
        let lock = OptionGroup::new("lock-group", Group::Lock.head())
            .row(self.lock_row(&page.lock, cx))
            .row(
                OptionRow::new("lock-on-close", page.on_close.name)
                    .about(page.on_close.about.text)
                    .control(
                        Toggle::new("lock-on-close-switch", page.on_close.on).on_flip(
                            self.elsewhere(cx, |on, _, cx| {
                                locking::switch_lock_on_close(on, cx);
                            }),
                        ),
                    ),
            );
        let choose = takes(&page.copying.times, locking::choose_copying);
        let copying = OptionGroup::new("copying-group", Group::Copying.head()).row(delay_row(
            "copying",
            &page.copying,
            self.elsewhere(cx, choose),
        ));
        let launch_file = page.launch_file.map(|delay| {
            let choose = takes(&delay.times, locking::choose_launch_file);
            OptionGroup::new("launch-file-group", Group::SapGui.head()).row(delay_row(
                "launch-file",
                &delay,
                self.elsewhere(cx, choose),
            ))
        });
        [touch_id, Some(lock), Some(copying), launch_file]
            .into_iter()
            .flatten()
            .fold(self.page(Page::Locking.title()), OptionPage::group)
    }

    fn touch_id_group(
        &mut self,
        group: TouchId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> OptionGroup {
        let mut drawn = OptionGroup::new("touch-id-group", tr!("app_settings.group.touch_id"));
        for (at, vault) in group.switches.iter().enumerate() {
            let stop = Stop::TouchId(vault.path.clone());
            let focus = self.stop(stop.clone(), cx);
            // From the vault and not from its place in the list: a press that
            // begins on one never ends on another.
            let id = ElementId::from(Arc::<Path>::from(vault.path.as_path()));
            let mut row = OptionRow::new((id.clone(), "row"), vault.name.clone())
                .sign(RowSign::Vault(VaultMark::of_vault(vault.shared)));
            if at > 0 {
                row = row.close();
            }
            if self.step.as_ref() == Some(&Step::TouchId(vault.path.clone())) {
                let cancel = QuietVerb::new("touch-id-cancel", tr!("common.cancel")).keys("escape");
                let cancel = cancel.on_click(cx.listener(|view, _, window, cx| {
                    view.back(window, cx);
                }));
                drawn = drawn.row(
                    row.verb(cancel)
                        .among_switches()
                        .under(self.touch_id_step(&vault.name, window, cx))
                        .stays_in_view(&self.scroll),
                );
                continue;
            }
            let mut toggle = Toggle::new((id, "touch-id"), vault.on)
                .name(vault.label.clone())
                .focus_handle(focus);
            if vault.enabled {
                let (path, this) = (vault.path.clone(), cx.weak_entity());
                toggle = toggle.on_flip(move |on, window, cx| {
                    let _ = this.update(cx, |view, cx| {
                        view.switch_touch_id(&path, on, window, cx);
                    });
                });
            }
            let row = row
                .about(vault.note.clone().unwrap_or_default())
                .control(toggle);
            drawn = drawn.row(match self.refusal(&stop) {
                Some(note) => row.under(note),
                None => row,
            });
        }
        // While one of them asks, what it asks is enough to read.
        if !matches!(self.step, Some(Step::TouchId(_))) {
            let limit = group.limit.map(|words| {
                let text = RowText::new("touch-id-limit", words);
                div().pt(u(dimension::SPACE_4)).child(text)
            });
            drawn = drawn.part(
                div()
                    .pt(u(1.))
                    .pb(u(7.))
                    .child(RowText::new("touch-id-about", group.about))
                    .children(limit),
            );
        }
        match group.mac_password {
            Some(option) => drawn.row(
                OptionRow::new("mac-password", option.name)
                    .about(option.about)
                    .control(Toggle::new("mac-password-switch", option.on).on_flip(
                        self.elsewhere(cx, |on, _, cx| {
                            touch_id::set_mac_password(on, cx);
                        }),
                    )),
            ),
            None => drawn,
        }
    }
}
