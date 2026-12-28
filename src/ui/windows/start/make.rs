//! The welcome, and the pages for a vault that is made here: its place, the
//! words or an own password, typed once as a try, and the emergency sheet.

use gpui::{
    App, Context, ElementInputHandler, Entity, ParentElement as _, PathPromptOptions, Styled as _,
    Window, div,
};
use gpui_component::input::{InputContentType, InputState};
use zeroize::Zeroizing;

use super::{StartView, two_lines};
use crate::app::services::first_start::FirstStartService;
use crate::app::start::Place;
use crate::app::start::flow::{FirstStart, ToCopy};
use crate::app::start::recall::Mark;
use crate::tr;
use crate::ui::ds::components::start::{
    Choices, Door, DoorSign, Hint, LargeField, SideCell, Slip, Slot, SlotMark, Stage, StartFrame,
    StartPage, StartRow, Way, Ways, WordSlots, WordTiles, WrittenPassword,
};
use crate::ui::ds::components::{FerrisMoment, TextField};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::start::{self as vm, ChoiceOf, Verdict};
use crate::ui::widgets::secret_input::{Secret, SecretInput};

impl StartView {
    pub(super) fn welcome(&mut self, cx: &mut Context<Self>) -> StartFrame {
        let doors = div()
            .flex()
            .gap(u(12.))
            .child(Door::new(
                1,
                DoorSign::Chest,
                tr!("start.welcome.create.title"),
                tr!("start.welcome.create.text"),
                cx.listener(|view, _, _, cx| view.act(cx, FirstStart::new_vault)),
            ))
            .child(Door::new(
                2,
                DoorSign::File,
                tr!("start.welcome.existing.title"),
                tr!("start.welcome.existing.text"),
                cx.listener(|view, _, _, cx| view.act(cx, FirstStart::existing_file)),
            ));
        let ways = Ways::new([Way::new(
            3,
            tr!("join.link.title"),
            cx.listener(|view, _, _, cx| view.join_one(cx)),
        )]);
        let page = StartPage::new(tr!("start.welcome.title"))
            .under_ferris()
            .lead(tr!("start.welcome.text"))
            .child(doors)
            .below(14., ways);
        StartFrame::new(Stage::Welcome, page).scene(FerrisMoment::welcome("start-ferris"))
    }

    // ----------------------------------------------------- the place --

    pub(super) fn place(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let page = vm::place_page(self.flow(cx));
        let chosen = page.choices.iter().position(|choice| choice.chosen);
        let whats: Vec<ChoiceOf> = page.choices.iter().map(|choice| choice.what).collect();
        let mut places = Choices::new(
            tr!("start.place.place"),
            self.places.clone(),
            chosen,
            cx.processor(move |view: &mut Self, n: usize, window, cx| {
                if let Some(what) = whats.get(n) {
                    view.choose_place(*what, window, cx);
                }
            }),
        );
        for choice in page.choices {
            let icon = match choice.what {
                ChoiceOf::ThisMac => FpIcon::Mac,
                ChoiceOf::ICloudDrive => FpIcon::Cloud,
                ChoiceOf::Other => FpIcon::Folder,
            };
            places = places.choice(icon, choice.title, choice.text);
        }
        let line = match page.error.clone() {
            Some(error) => Some(Hint::danger("start-error", error)),
            None => page
                .sentence
                .map(|sentence| Hint::plain("start-where", sentence)),
        };
        let (wrong, why_not) = (page.error, page.why_not);
        let lead = match self.neighbour(cx) {
            Some(vault) => two_lines(
                tr!("start.another.beside", vault = vault),
                tr!("start.another.place"),
            ),
            None => tr!("start.place.text"),
        };
        let page = StartPage::new(tr!("start.place.title"))
            .lead(lead)
            .child(TextField::new(
                "start-name",
                &self.name,
                tr!("start.place.name"),
            ))
            .below(18., places)
            .maybe_below(12., line)
            .went_wrong(wrong)
            .action(self.main_action(page.button, window, cx).why_not(why_not));
        self.dotted(StartFrame::new(Stage::Low, page), cx)
    }

    /// The dots of the page.
    fn dotted(&self, frame: StartFrame, cx: &gpui::App) -> StartFrame {
        match vm::dot(self.flow(cx).step()) {
            Some(n) => frame.step(n, vm::dot_spoken(n)),
            None => frame,
        }
    }

    pub(super) fn choose_place(
        &mut self,
        what: ChoiceOf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match what {
            ChoiceOf::ThisMac => self.act(cx, |flow| flow.choose_place(Place::ThisMac)),
            ChoiceOf::ICloudDrive => self.act(cx, |flow| flow.choose_place(Place::ICloudDrive)),
            ChoiceOf::Other => self.choose_a_folder(window, cx),
        }
        window.focus(&self.places, cx);
    }

    /// The arrows go through the places and stop before the last one, which
    /// opens a dialog: nobody expects one from an arrow.
    pub(super) fn move_place(
        &mut self,
        by: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.places.is_focused(window) {
            return false;
        }
        let choices = vm::place_page(self.flow(cx)).choices;
        let now = choices.iter().position(|choice| choice.chosen);
        let next = now.unwrap_or(0).checked_add_signed(by);
        if let Some(choice) = next.and_then(|n| choices.get(n))
            && choice.what != ChoiceOf::Other
        {
            self.choose_place(choice.what, window, cx);
        }
        true
    }

    fn choose_a_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let visit = self.visit;
        let folders = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr!("start.place.other.choose")),
        });
        cx.spawn_in(window, async move |view, cx| {
            let Ok(Ok(Some(folders))) = folders.await else {
                return;
            };
            let _ = view.update(cx, |view, cx| {
                if let Some(folder) = folders.into_iter().next()
                    && view.visit == visit
                {
                    view.service
                        .update(cx, |service, cx| service.folder_chosen(folder, cx));
                }
            });
        })
        .detach();
    }

    // -------------------------------------------- the master password --

    pub(super) fn words(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let roll = SideCell::roll(
            "start-roll",
            tr!("start.words.roll"),
            cx.listener(|view, _, _, cx| view.act(cx, FirstStart::roll)),
        );
        let flow = self.flow(cx);
        let mut words = words_of(flow.words().map(|words| words.password()));
        if self.covered {
            words.iter_mut().for_each(|word| word.clear());
        }
        let previous = flow.has_words_before().then(|| {
            self.verb(
                "start-previous",
                tr!("start.words.previous"),
                |view, _, cx| view.act(cx, FirstStart::words_before),
                cx,
            )
        });
        let own = self.verb(
            "start-own",
            tr!("start.words.own"),
            |view, _, cx| view.act(cx, FirstStart::make_up_own),
            cx,
        );
        let page = StartPage::new(tr!("start.words.title"))
            .lead(tr!("start.words.text"))
            .child_that_gives(
                WordTiles::new(tr!("start.words.title"), words, roll).assistive(self.assistive),
            )
            .below(14., Hint::plain("start-how", tr!("start.words.how")))
            .below(dimension::SPACE_8, nobody_resets())
            .action(self.main_action(tr!("start.go_on"), window, cx))
            .others(previous)
            .other(own);
        self.dotted(StartFrame::new(Stage::Low, page), cx)
    }

    fn password_field(
        &self,
        input: &gpui::Entity<gpui_component::input::InputState>,
        content_type: InputContentType,
        window: &Window,
        cx: &gpui::App,
    ) -> LargeField {
        let name = tr!("glossary.password.master");
        let field = SecretInput::new(input, true, Some(content_type))
            .name(name.clone())
            .framed_elsewhere_in(LargeField::TEXT);
        LargeField::new(name, field).focused(Self::is_focused(input, window, cx))
    }

    pub(super) fn own(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let page = vm::own_page(self.flow(cx));
        let hint = match page.verdict {
            Verdict::Nothing => None,
            Verdict::Good(said) => Some(Hint::good("start-verdict", said)),
            Verdict::Easy {
                said,
                why,
                what_helps,
            } => Some(Hint::attention_to("start-verdict", said, Some(why)).then(what_helps)),
        };
        let roll = self.verb(
            "start-use-words",
            tr!("start.own.roll"),
            |view, _, cx| view.act(cx, FirstStart::use_words),
            cx,
        );
        let page = StartPage::new(tr!("start.own.title"))
            .lead(tr!("start.own.text"))
            .child(self.password_field(&self.own, InputContentType::NewPassword, window, cx))
            .maybe_below(14., self.others_may_listen())
            .maybe_below(14., hint)
            .maybe_below(14., pasted(&self.own, cx))
            .below(14., nobody_resets())
            .action(
                self.main_action(tr!("start.go_on"), window, cx)
                    .why_not(page.why_not),
            )
            .other(roll);
        self.dotted(StartFrame::new(Stage::Low, page), cx)
    }

    pub(super) fn repeat(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let page = vm::confirm_page(self.flow(cx));
        let own = self.flow(cx).takes_own();
        let hint = match (page.wrong.clone(), page.calm.clone()) {
            // An own password that was a different one needs no sentence more.
            (Some(wrong), Some(calm)) if !own => {
                Some(Hint::danger("start-wrong", wrong).then(calm))
            }
            (Some(wrong), _) => Some(Hint::danger("start-wrong", wrong)),
            (None, calm) => calm.map(|calm| Hint::plain("start-calm", calm)),
        };
        let sheet = StartPage::new(tr!("start.confirm.title")).lead(page.instruction.clone());
        let sheet = if own {
            let field = self
                .password_field(&self.again, InputContentType::Password, window, cx)
                .error(page.wrong.is_some());
            sheet.child(field).other(self.verb(
                "start-look",
                tr!("start.confirm.look_again"),
                |view, _, cx| view.act(cx, FirstStart::look_again),
                cx,
            ))
        } else {
            sheet.child(self.slots(&page, cx))
        };
        let sheet = sheet
            .maybe_below(14., self.others_may_listen())
            .maybe_below(14., hint)
            .maybe_below(14., pasted(&self.again, cx))
            .went_wrong(page.wrong)
            .action(
                self.main_action(page.button, window, cx)
                    .why_not(page.why_not),
            );
        self.dotted(StartFrame::new(Stage::Low, sheet), cx)
    }

    fn slots(&self, page: &vm::ConfirmPage, cx: &mut Context<Self>) -> WordSlots {
        let again = SideCell::look(
            "start-look",
            tr!("start.confirm.look_again"),
            cx.listener(|view, _, _, cx| view.act(cx, FirstStart::look_again)),
        );
        let recall = self.flow(cx).recall();
        let slots = (page.fields.iter().enumerate())
            .map(|(n, (name, mark))| {
                let waiting = self.slots.waiting(n, recall.at());
                let mut word =
                    Zeroizing::new(String::with_capacity(recall.word(n).len() + waiting.len()));
                if !self.covered {
                    word.push_str(recall.word(n));
                    word.push_str(waiting);
                }
                let says = page.says(*mark);
                let mark = match mark {
                    Mark::None => SlotMark::None,
                    Mark::Right => SlotMark::Right,
                    Mark::Wrong => SlotMark::Wrong,
                };
                Slot {
                    name: name.clone(),
                    word,
                    mark,
                    focus: self.slots.focus[n].clone(),
                    says,
                }
            })
            .collect();
        let view = cx.entity();
        WordSlots::new(slots, again, move |bounds, focus, window, cx| {
            window.handle_input(focus, ElementInputHandler::new(bounds, view.clone()), cx);
        })
        .assistive(self.assistive)
    }

    // --------------------------------------------- the emergency sheet --

    pub(super) fn sheet(&mut self, window: &Window, cx: &mut Context<Self>) -> StartFrame {
        let flow = self.flow(cx);
        let Some(page) = vm::sheet_page(flow) else {
            return self.welcome(cx);
        };
        let secret = match flow.secret_to_copy() {
            Some(ToCopy::Words(words)) => Some((true, Zeroizing::new(words.password().to_owned()))),
            Some(ToCopy::Own(own)) => Some((false, Zeroizing::new(own.to_owned()))),
            None => None,
        };
        let shown = secret.is_some();
        let line = match page.error {
            Some(error) => Hint::danger("start-error", error),
            None => Hint::known(
                "start-not-printed",
                FpIcon::Security,
                tr!("start.sheet.not_printed"),
            ),
        };
        let row = page.to_copy.map(|title| {
            let (icon, does) = if shown {
                (FpIcon::EyeOff, tr!("start.sheet.hide"))
            } else {
                (FpIcon::Eye, tr!("start.sheet.show"))
            };
            let show = self.verb(
                "start-show",
                does,
                move |view, _, cx| view.act(cx, |flow| flow.show_secret(!shown)),
                cx,
            );
            let show = if shown { show.keys("escape") } else { show };
            StartRow::verb(icon, title, tr!("start.sheet.only_here"), show)
        });
        let label = if page.goes_on {
            tr!("start.go_on")
        } else {
            tr!("start.sheet.print")
        };
        let save = self.verb(
            "start-pdf",
            tr!("start.sheet.save_pdf"),
            |view, _, cx| view.save_as_pdf(cx),
            cx,
        );
        let second = if page.goes_on {
            self.verb(
                "start-print-again",
                tr!("start.sheet.print"),
                |view, window, cx| view.print(window, cx),
                cx,
            )
        } else {
            self.verb(
                "start-without-the-sheet",
                tr!("start.sheet.go_without"),
                |view, _, cx| view.sheet_done(cx),
                cx,
            )
        };
        let cleared =
            (page.cleared).map(|why| Hint::known("start-cleared", FpIcon::ChestShut, why));
        let sheet = StartPage::new(tr!("start.sheet.title"))
            .lead(page.text)
            .line(line)
            .children(cleared);
        // While the words are open, what hides them comes first and is in view
        // once they open. Before that the row stands at the end.
        let sheet = match row {
            Some(row) if shown => sheet.first(row.first()),
            row => sheet
                .child_that_fills(div())
                .children(row.map(StartRow::alone)),
        };
        let sheet = sheet
            .action(self.main_action(label, window, cx))
            .other(save)
            .other(second);
        let stage = if shown { Stage::High } else { Stage::Slip };
        let frame = StartFrame::new(stage, sheet);
        let frame = match secret {
            Some((true, words)) => {
                let how = SideCell::words(tr!("start.sheet.words_how"));
                let tiles = WordTiles::new(tr!("start.words.title"), words_of(Some(&words)), how);
                frame.scene(tiles.assistive(self.assistive).on_the_ground())
            }
            Some((false, own)) => frame.scene(
                WrittenPassword::new(tr!("glossary.password.master"), own)
                    .assistive(self.assistive),
            ),
            None => frame
                .scene(
                    Slip::new(
                        tr!("start.paper.title"),
                        page.slip_vault,
                        tr!("start.sheet.slip.by_hand"),
                    )
                    .fact(tr!("start.paper.fact.file"), page.slip_file)
                    .fact(tr!("start.paper.fact.kept_in"), page.slip_way),
                )
                .over_the_scene(),
        };
        self.dotted(frame, cx)
    }

    /// Prints, and goes on once there is a sheet.
    pub(super) fn sheet_action(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.flow(cx).has_sheet() {
            self.sheet_done(cx);
        } else {
            self.print(window, cx);
        }
    }

    pub(super) fn sheet_done(&self, cx: &mut Context<Self>) {
        self.service.update(cx, FirstStartService::sheet_done);
    }

    fn print(&self, window: &Window, cx: &mut Context<Self>) {
        let window = window.window_handle();
        self.service
            .update(cx, |service, cx| service.print_sheet(window, cx));
    }

    pub(super) fn save_as_pdf(&mut self, cx: &mut Context<Self>) {
        let Some(sheet) = self.service.read(cx).sheet() else {
            return;
        };
        let folder = self.flow(cx).folders().documents();
        let file = cx.prompt_for_new_path(&folder, Some(&sheet.file_name()));
        let service = self.service.downgrade();
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(file))) = file.await {
                cx.update(|cx| FirstStartService::save_sheet(service, &sheet, file, cx));
            }
        })
        .detach();
    }
}

/// What has to be known before the vault is made, on the page with the words
/// and on the one for an own password.
fn nobody_resets() -> Hint {
    Hint::plain_to(
        "start-no-reset",
        tr!("start.password.nobody_resets"),
        tr!("start.password.write_down"),
    )
    .then(tr!("start.password.sheet"))
}

/// What a field for an own password says about a paste it did not take.
fn pasted(field: &Entity<InputState>, cx: &App) -> Option<Hint> {
    let words = SecretInput::turned_away(field, Secret::Password, cx)?;
    Some(Hint::attention("start-pasted", words))
}

/// The words one by one, each in memory that is wiped.
fn words_of(password: Option<&str>) -> Vec<Zeroizing<String>> {
    let words = password.into_iter().flat_map(|words| words.split(' '));
    words.map(|word| Zeroizing::new(word.to_owned())).collect()
}
