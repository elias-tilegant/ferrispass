//! The questions of the entry editor: a field was changed here and elsewhere,
//! or the entry was deleted while it was edited. They stand between the header
//! and the fields, in the look of the old window's other questions.

use gpui::{
    AnyElement, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{Sizable as _, h_flex, v_flex};
use zeroize::Zeroizing;

use crate::keepass::{Deleted, EntryField, FieldQuestion};
use crate::ui::app_shell::AppShell;
use crate::ui::app_shell::entry_edit::{Asked, Choice};
use crate::ui::palette;
use crate::ui::widgets::interaction::{Interaction as _, Labelled as _};
use crate::ui::widgets::line;
use crate::{tp, tr};

/// Nothing while there is nothing to ask.
pub fn banner(shell: &AppShell, cx: &mut Context<AppShell>) -> Option<AnyElement> {
    let edit = shell.entry_edit();
    if let Some(deleted) = edit.deleted() {
        return Some(
            card()
                .child(deleted_question(deleted, cx))
                .into_any_element(),
        );
    }
    if edit.asked().is_empty() {
        return None;
    }
    let questions: Vec<AnyElement> = edit
        .asked()
        .iter()
        .enumerate()
        .map(|(index, asked)| field_question(shell, index, asked, cx))
        .collect();
    // A few questions fit. More of them scroll, so that the form below and the
    // buttons under it never leave the window. The line above them stays, and
    // says that there are more than the ones in view.
    let several = (questions.len() > 1).then(|| {
        let open = edit.asked().iter().filter(|it| it.choice.is_none()).count();
        div()
            .flex_shrink_0()
            .px_5()
            .pt_3()
            .bg(palette::orange_soft())
            .text_xs()
            .text_color(palette::text_muted())
            .child(tp!("editor.changed.open_questions", open))
    });
    Some(
        v_flex()
            .flex_shrink_0()
            .children(several)
            .child(
                div()
                    .id("entry-questions")
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .child(card().children(questions)),
            )
            .into_any_element(),
    )
}

fn card() -> gpui::Div {
    v_flex()
        .flex_shrink_0()
        .gap_4()
        .px_5()
        .py_3()
        .bg(palette::orange_soft())
        .border_b_1()
        .border_color(palette::orange_border())
}

fn sentence(text: SharedString) -> gpui::Div {
    div().text_sm().text_color(palette::text()).child(text)
}

fn deleted_question(deleted: Deleted, cx: &mut Context<AppShell>) -> AnyElement {
    let (text, button) = match deleted {
        Deleted::InTrash(_) => (
            tr!("editor.deleted.in_trash"),
            tr!("editor.deleted.put_back"),
        ),
        Deleted::ForGood => (
            tr!("editor.deleted.for_good"),
            tr!("editor.deleted.save_as_new"),
        ),
    };
    v_flex()
        .gap_2()
        .child(sentence(text))
        .child(h_flex().child(choice_button(
            "entry-bring-back",
            button,
            false,
            cx.listener(|shell: &mut AppShell, _: &ClickEvent, window, cx| {
                shell.bring_entry_back(window, cx);
            }),
        )))
        .into_any_element()
}

pub(crate) fn question_text(question: &FieldQuestion) -> SharedString {
    match &question.field {
        EntryField::Title => tr!("editor.changed.title"),
        EntryField::Username => tr!("editor.changed.username"),
        EntryField::Password => tr!("editor.changed.password"),
        EntryField::Url => tr!("editor.changed.url"),
        EntryField::Notes => tr!("editor.changed.notes"),
        EntryField::OneTimeCode => tr!("editor.changed.one_time_code"),
        EntryField::Expires => tr!("editor.changed.expires"),
        EntryField::Folder => tr!("editor.changed.folder"),
        EntryField::Extra(key) if question.removed_here => {
            tr!("editor.changed.extra_removed_here", field = line(key))
        }
        EntryField::Extra(key) if question.theirs.is_none() => {
            tr!("editor.changed.extra_gone", field = line(key))
        }
        EntryField::Extra(key) => tr!("editor.changed.extra", field = line(key)),
    }
}

fn field_question(
    shell: &AppShell,
    index: usize,
    asked: &Asked,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let question = &asked.question;
    let mine = if question.removed_here {
        tr!("editor.changed.remove_field")
    } else {
        tr!("editor.changed.keep_mine")
    };
    let other = if question.theirs.is_none() {
        tr!("editor.changed.remove_field")
    } else {
        tr!("editor.changed.take_other")
    };
    v_flex()
        .gap_2()
        .child(sentence(question_text(question)))
        .children(other_value(shell, index, asked, cx))
        .child(
            h_flex()
                .gap_2()
                .child(choice_button(
                    ("entry-keep-mine", index),
                    mine,
                    asked.choice == Some(Choice::Mine),
                    cx.listener(move |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                        shell.choose_for_field(index, Choice::Mine, window, cx);
                    }),
                ))
                .child(choice_button(
                    ("entry-take-other", index),
                    other,
                    asked.choice == Some(Choice::Other),
                    cx.listener(move |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                        shell.choose_for_field(index, Choice::Other, window, cx);
                    }),
                )),
        )
        .into_any_element()
}

fn is_covered(asked: &Asked) -> bool {
    asked.question.secret && !asked.shown
}

/// The start of the other value ([`line`]). A covered one has the same
/// number of dots whatever it is, so that not even its length shows. GPUI has
/// no string type that wipes itself, so for a value that is shown the wrapper
/// ends here, for the frames in which it is on screen.
pub(crate) fn value_on_screen(asked: &Asked) -> SharedString {
    if is_covered(asked) {
        return "••••••••••••".into();
    }
    let theirs = asked.question.theirs.as_ref();
    let shown = theirs.map(|value| Zeroizing::new(line(&value.text)));
    SharedString::new(shown.as_deref().map_or("", String::as_str))
}

/// The other value, so that the person knows what they choose between. A
/// secret stays covered until its eye is clicked, as everywhere in the app.
fn other_value(
    shell: &AppShell,
    index: usize,
    asked: &Asked,
    cx: &mut Context<AppShell>,
) -> Option<AnyElement> {
    let theirs = asked.question.theirs.as_ref()?;
    let row = h_flex().gap_2().items_center().min_w(px(0.)).text_xs();
    if theirs.text.is_empty() {
        return Some(
            row.text_color(palette::text_muted())
                .child(tr!("editor.changed.there_empty"))
                .into_any_element(),
        );
    }
    let covered = is_covered(asked);
    let value: SharedString = if asked.question.field == EntryField::Folder {
        shell
            .folder_name(&theirs.text, cx)
            .unwrap_or_default()
            .into()
    } else {
        value_on_screen(asked)
    };
    let eye = asked.question.secret.then(|| {
        div()
            .id(("entry-show-other", index))
            .labelled(if covered {
                tr!("editor.changed.show_other")
            } else {
                tr!("editor.changed.hide_other")
            })
            .flex_shrink_0()
            .p_1()
            .rounded(px(4.))
            .hover_press(palette::orange_border())
            .child(
                gpui_component::Icon::from(if covered {
                    gpui_component::IconName::Eye
                } else {
                    gpui_component::IconName::EyeOff
                })
                .with_size(gpui_component::Size::Size(px(14.)))
                .text_color(palette::text_muted()),
            )
            .on_click(
                cx.listener(move |shell: &mut AppShell, _: &ClickEvent, _, cx| {
                    shell.toggle_other_value(index, cx);
                }),
            )
    });
    Some(
        row.child(
            div()
                .flex_shrink_0()
                .text_color(palette::text_muted())
                .child(tr!("editor.changed.there")),
        )
        .child(
            div()
                .min_w(px(0.))
                .max_h(px(64.))
                .overflow_hidden()
                .text_color(palette::text())
                .when(asked.question.secret, |this| {
                    this.font_family("JetBrains Mono")
                })
                .child(value),
        )
        .children(eye)
        .into_any_element(),
    )
}

fn choice_button(
    id: impl Into<ElementId>,
    text: SharedString,
    chosen: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .h(px(28.))
        .px_3()
        .rounded(px(6.))
        .bg(palette::panel())
        .border_1()
        .border_color(if chosen {
            palette::text()
        } else {
            palette::border_strong()
        })
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(palette::text())
        .flex()
        .items_center()
        .justify_center()
        .gap_1()
        .hover_press(palette::border())
        // A mark, not only a color. The accent is for the button that saves.
        .when(chosen, |this| {
            this.child(
                gpui_component::Icon::from(gpui_component::IconName::Check)
                    .with_size(gpui_component::Size::Size(px(12.)))
                    .text_color(palette::text()),
            )
        })
        .child(text)
        .on_click(on_click)
        .into_any_element()
}
