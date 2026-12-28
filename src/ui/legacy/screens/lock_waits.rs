//! The lock while a change is not in its file yet: the lock screen, with what
//! becomes of the change where the password would be.
//!
//! What shows is decided in `ui::vm::lock_waits`; this file only draws it. The
//! title and the name stand where they do on the lock screen. Below them comes
//! what is wrong, and then the button: whoever reads from the top knows what a
//! press is about. The place of the figure above them is empty: something can
//! still be lost here, and Ferris is not where that is. The other way out is in
//! the strip at the bottom, so neither a try nor a longer reason moves it.

use gpui::{
    AnyElement, ClickEvent, Context, Div, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Styled as _, Window, div,
};

use super::unlock::{
    BUTTON_WIDTH, action, content, frame, nobody, pending, place, said_above, said_below, scrolls,
    spoken_heading, strip,
};
use crate::tr;
use crate::ui::app_shell::{AppShell, WaitingLock};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::{Button, ButtonSize, NoteTone};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::lock_waits::{Stage, Way};

pub fn render(
    screen: &WaitingLock,
    shell: &AppShell,
    window: &mut Window,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let place = place(None, window);
    // The next lock screen begins with him asleep.
    shell.ride().end();
    let names = screen.names();
    let names = names.as_ref().map(|(names, paths)| (names, paths));
    let heading = spoken_heading(screen.facts.title(), names, screen.waits_for_several(), cx);
    let (action, back) = match screen.facts.stage() {
        Stage::Saving { slow } => {
            let line = pending(tr!("lock.waiting.saving"), cx);
            let slow = slow.map(|slow| said_below([("locked-slow", NoteTone::Hint, slow)], cx));
            (line.children(slow), None)
        }
        Stage::Failed {
            way,
            can_press,
            second,
            why,
        } => {
            let reason = ("locked-reason", NoteTone::Reason, screen.whose(why));
            let action = action()
                .child(said_above([reason], cx))
                .child(help(way, can_press, cx))
                .children(second.map(|second| other_way(second, cx)));
            (action, None)
        }
        Stage::Question {
            can_press,
            warns,
            not_now,
        } => {
            let warns = ("locked-lost", NoteTone::Attention, warns);
            // It comes and goes with a try, and the button must not move then.
            let not_now = not_now.map(|it| ("locked-not-now", NoteTone::Hint, it));
            let action = action()
                .child(said_above([warns], cx))
                .child(discard(can_press, cx))
                .children(not_now.map(|not_now| said_below([not_now], cx)));
            (action, Some(leave_it(cx)))
        }
    };
    let quiet = back.or_else(|| screen.facts.offers_to_discard().then(|| ask_to_discard(cx)));
    // Such as why FerrisPass does not quit yet.
    let answer = shell.answer_on_the_lock_screen().map(|words| {
        let said = ("locked-answer", NoteTone::Attention, words);
        said_below([said], cx)
    });
    let content = content(&place, nobody(&place), heading)
        .child(action)
        .children(answer)
        .id("locked-content");
    frame()
        .debug_selector(|| "locked-waiting".into())
        .bg(cx.ds().colors.bg_window.hsla)
        .child(scrolls(content, shell.lock_scroll(), window, cx))
        .child(strip().children(quiet))
        .into_any_element()
}

/// The one thing that can help.
fn help(way: Way, can_press: bool, cx: &mut Context<AppShell>) -> Div {
    let id = id(way);
    wide(id).child(
        Button::large(id, way.button())
            .default_button()
            .disabled(!can_press)
            .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                shell.help_the_waiting_save(way, window, cx);
            })),
    )
}

/// The quiet way below it, where the lock screen has its own.
fn other_way(way: Way, cx: &mut Context<AppShell>) -> Div {
    let id = id(way);
    let button = Button::quiet(id, way.button()).on_click(cx.listener(
        move |shell, _: &ClickEvent, window, cx| shell.help_the_waiting_save(way, window, cx),
    ));
    div()
        .debug_selector(move || id.into())
        .flex_none()
        .pt(u(dimension::SPACE_12))
        .child(button)
}

fn id(way: Way) -> &'static str {
    match way {
        Way::SaveAgain => "locked-retry-save",
        Way::Unlock => "locked-unlock-unsaved",
    }
}

/// Gives the changes up. Return does only for somebody who went to this button
/// with Tab.
fn discard(can_press: bool, cx: &mut Context<AppShell>) -> Div {
    wide("locked-discard-confirm").child(
        Button::danger("locked-discard-confirm", tr!("lock.waiting.discard_now"))
            .size(ButtonSize::Capsule44)
            .disabled(!can_press)
            .on_click(cx.listener(|shell, _: &ClickEvent, _, cx| {
                shell
                    .state()
                    .update(cx, |state, cx| state.discard_deferred_saves_and_lock(cx));
            })),
    )
}

/// The place of the one button, which the tests find by `id`.
fn wide(id: &'static str) -> Div {
    div()
        .debug_selector(move || id.into())
        .flex()
        .flex_col()
        .w(u(BUTTON_WIDTH))
}

fn ask_to_discard(cx: &mut Context<AppShell>) -> Div {
    in_the_strip("locked-discard-arm").child(
        Button::quiet("locked-discard-arm", tr!("lock.waiting.discard")).on_click(
            cx.listener(|shell, _: &ClickEvent, window, cx| shell.ask_to_discard(true, window, cx)),
        ),
    )
}

fn leave_it(cx: &mut Context<AppShell>) -> Div {
    in_the_strip("locked-discard-cancel").child(
        Button::quiet("locked-discard-cancel", tr!("common.back")).on_click(
            cx.listener(|shell, _: &ClickEvent, window, cx| {
                shell.ask_to_discard(false, window, cx)
            }),
        ),
    )
}

fn in_the_strip(id: &'static str) -> Div {
    div().debug_selector(move || id.into())
}
