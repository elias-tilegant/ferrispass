//! The sheet that says what to do about a vault that is not saved.
//!
//! The status bar has room for the reason and a button; here is all of it,
//! with what FerrisPass can do about it. What it says is decided in
//! `ui::vm::save`; this file only draws it.
//!
//! Tab stays among its buttons, Return presses the default one and Escape
//! closes it, like a click next to it does. It goes by itself once the vault
//! is saved. An encrypted copy does not close it: where that went, and what to
//! do next, stands here afterwards.

use gpui::{
    AnyElement, ClickEvent, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    div, px,
};
use gpui_base::{FocusTrapElement as _, TestSupportExt as _};

use crate::app::actions::SaveVault;
use crate::tr;
use crate::ui::app_shell::AppShell;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{Announcement, prose};
use crate::ui::ds::components::{Button, NoteTone, box_shadows, field_note};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};
use crate::ui::vm;
use crate::ui::vm::save::CopyButton;

/// As wide as a sentence is easy to read.
const WIDTH: f32 = 440.;

pub fn render(shell: &AppShell, cx: &mut Context<AppShell>) -> Option<AnyElement> {
    let about_the_copy = shell.about_the_copy(cx);
    let sheet = vm::save::sheet(shell.state().read(cx).save_advice()?, &about_the_copy);
    let colors = cx.ds().colors;
    let close = Button::secondary("not-saved-close", tr!("action.close.label"))
        .on_click(cx.listener(|shell, _: &ClickEvent, _, cx| shell.close_save_advice(cx)));
    let create_again = sheet.create_again.map(|label| {
        Button::secondary("not-saved-create-again", label).on_click(cx.listener(
            |shell, _: &ClickEvent, _, cx| {
                // As after "Save again": what comes of it shows in the bar.
                shell.close_save_advice(cx);
                let state = shell.state().clone();
                state.update(cx, |state, cx| state.make_the_file_again(cx));
            },
        ))
    });
    let copies = shell.a_copy_is_on_its_way();
    let copy = sheet.copy.map(|place| {
        let button = match place {
            CopyButton::IsTheWay => Button::primary,
            CopyButton::WasTheWay | CopyButton::Besides => Button::secondary,
        };
        let button = button("not-saved-copy", tr!("save.copy.button"))
            .loading(copies)
            .on_click(cx.listener(|shell, _: &ClickEvent, _, cx| shell.save_a_copy(cx)));
        (place, button)
    });
    let (besides, copy) = match copy {
        Some((CopyButton::Besides, button)) => (Some(button), None),
        copy => (None, copy),
    };
    // From left to right, and Tab goes the same way.
    let buttons = match (sheet.action, copy) {
        (Some(action), _) => {
            let save = Button::primary("not-saved-action", action)
                .default_button()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(SaveVault), cx));
            vec![Some(close), create_again, Some(save)]
        }
        (None, Some((CopyButton::IsTheWay, copy))) => {
            vec![Some(close), Some(copy.default_button())]
        }
        (None, copy) => vec![copy.map(|(_, copy)| copy), Some(close.default_button())],
    };
    // What came of a copy, once, wherever the keyboard is.
    let news = sheet.copy_failed.clone().or_else(|| {
        let saved = about_the_copy.saved.as_ref();
        saved.map(vm::save::the_copy_is)
    });
    let text = div()
        .id("not-saved-text")
        .flex()
        .flex_col()
        .min_h(px(0.))
        .overflow_y_scroll()
        .gap(u(dimension::SPACE_12))
        .child(sentence(
            "not-saved-title",
            sheet.title.clone(),
            TextStyle::Title3,
            colors.text_primary.hsla,
        ))
        .children(sheet.sentences.into_iter().enumerate().map(|(at, it)| {
            let id = ("not-saved-sentence", at);
            sentence(id, it, TextStyle::Body, colors.text_primary.hsla)
        }))
        .children(sheet.exactly.map(|exactly| {
            sentence(
                "not-saved-exactly",
                exactly,
                TextStyle::Callout,
                colors.text_secondary.hsla,
            )
        }))
        .children(
            (sheet.copy_failed)
                .map(|why| field_note("not-saved-copy-failed", NoteTone::Error, why, cx)),
        )
        .children(news.map(|news| Announcement::new("not-saved-copy-news", news)));
    let card = div()
        .id("not-saved")
        .debug_selector(|| "not-saved".into())
        .role(Role::Dialog)
        .aria_label(sheet.title)
        .flex()
        .flex_col()
        .w(u(WIDTH))
        .max_w_full()
        .max_h_full()
        .gap(u(dimension::SPACE_24))
        .p(u(dimension::SPACE_24))
        .rounded(px(dimension::RADIUS_LG))
        .bg(colors.bg_elevated.hsla)
        .shadow(box_shadows(&colors.raised))
        // A click on the text is not one next to the sheet.
        .occlude()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(text)
        // Away from the row that may solve it.
        .children(besides.map(|copy| div().flex().flex_none().child(copy)))
        .child(
            div()
                .flex()
                .flex_none()
                .justify_end()
                .gap(u(dimension::SPACE_8))
                .children(buttons.into_iter().flatten()),
        );
    let around = scrim(cx)
        .bg(colors.scrim.hsla)
        .child(card.focus_trap("not-saved-focus", shell.save_advice_focus()));
    Some(around.into_any_element())
}

/// What lies around the sheet, over the vault.
fn scrim(cx: &mut Context<AppShell>) -> Stateful<Div> {
    div()
        .id("not-saved-scrim")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p(u(dimension::SPACE_24))
        .occlude()
        .on_click(cx.listener(|shell, _: &ClickEvent, _, cx| shell.close_save_advice(cx)))
}

/// One node for VoiceOver, which reads it as a whole.
fn sentence(
    id: impl Into<ElementId>,
    words: SharedString,
    style: TextStyle,
    color: Hsla,
) -> impl IntoElement {
    div()
        .id(id)
        // The tests find the node through this; in the app it is the plain
        // element.
        .test_support()
        .role(Role::Label)
        .aria_value(words.clone())
        .text_style(style)
        .text_color(color)
        .child(prose(words))
}
