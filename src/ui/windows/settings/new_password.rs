//! The step that gives a vault another master password.

use std::path::Path;

use gpui::{Context, IntoElement, ParentElement as _, Styled as _, Window, div};

use super::SettingsView;
use super::steps::Pressed;
use crate::keepass::master_password::judge_master_password;
use crate::platform::person;
use crate::tr;
use crate::ui::ds::components::main_window::QuietVerb;
use crate::ui::ds::components::settings::{InView, NoteSign, RowNote, RowText, Unfolds};
use crate::ui::ds::components::{Button, ButtonSize};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::settings::new_password::{self, Field};

const FIELDS: [(&str, Field); 3] = [
    ("password-now", Field::Current),
    ("password-new", Field::New),
    ("password-again", Field::Again),
];

impl SettingsView {
    pub(super) fn new_password_step(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let elsewhere = self
            .vault(cx)
            .and_then(|facts| facts.new_password_elsewhere());
        let elsewhere = elsewhere.map(|words| {
            let text = RowText::new("password-elsewhere", words);
            div().pt(u(dimension::SPACE_12)).child(text)
        });
        let fields = FIELDS.map(|(id, field)| {
            let label = field.label();
            let drawn = self.password_field(id, field, label.clone(), window, cx);
            let drawn = drawn.label(label).error(self.wrong_at(Some(field)));
            let drawn = div().pt(u(dimension::SPACE_12)).child(drawn);
            InView::new((id, 0usize), &self.scroll, drawn).error(self.error_at(Some(field)))
        });
        let about_all = self.wrong_at(None).map(|words| {
            let note = RowNote::new("password-wrong", NoteSign::Bad, words);
            InView::new("password-wrong-note", &self.scroll, note).error(self.error_at(None))
        });
        let mut all = FIELDS.iter().map(|(_, field)| *field);
        let all_have_something = all.all(|field| self.fields.has_something(field, cx));
        let change = Button::primary("password-change", new_password::change())
            .why_not(new_password::why_not(all_have_something))
            .size(ButtonSize::Capsule32)
            .on_click(cx.listener(|view, _, window, cx| {
                view.send(Pressed::Button, window, cx);
            }));
        let cancel = QuietVerb::new("password-cancel", tr!("common.cancel"))
            .keys("escape")
            .on_click(cx.listener(|view, _, window, cx| view.back(window, cx)));
        let answers = div()
            .flex()
            .items_center()
            .pt(u(dimension::SPACE_12))
            .gap(u(dimension::SPACE_4))
            .child(change)
            .child(cancel);
        Unfolds::new(
            "password-step",
            div()
                .children(fields)
                .children(self.unguarded())
                .children(elsewhere)
                .children(about_all)
                .child(InView::new("password-answers", &self.scroll, answers)),
        )
    }

    pub(super) fn change_password(
        &mut self,
        vault: &Path,
        pressed: Pressed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_empty = |field: &Field| !self.fields.has_something(*field, cx);
        let fields = FIELDS.map(|(_, field)| field);
        if let Some(first) = fields.into_iter().find(is_empty) {
            match pressed {
                // On to the next empty one, or to one before it.
                Pressed::Return(filled) if !is_empty(&filled) => {
                    let mut after = fields.into_iter().skip(filled as usize + 1);
                    let next = after.find(is_empty).unwrap_or(first);
                    let input = self.fields.password(next);
                    input.update(cx, |input, cx| input.focus(window, cx));
                }
                Pressed::Return(_) | Pressed::Button => {
                    self.is_wrong(Some(first), new_password::missing(first), window, cx);
                }
            }
            return;
        }
        let current = self.fields.typed(Field::Current, cx);
        let new = self.fields.typed(Field::New, cx);
        let again = self.fields.typed(Field::Again, cx);
        if let Err((field, words)) = new_password::typed_twice(&new, &again) {
            self.is_wrong(Some(field), words, window, cx);
            return;
        }
        let names = person::names();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let begun = self.state.update(cx, |state, cx| {
            state.change_master_password(vault, &current, new, &names, judge_master_password, cx)
        });
        match begun {
            Ok(()) => self.back(window, cx),
            Err(why) => {
                let (field, words) = new_password::refused(why);
                self.is_wrong(field, words, window, cx);
            }
        }
    }
}
