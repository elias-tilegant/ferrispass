//! The lock screen: Ferris on the chest, one sentence, the vault's name and one
//! button.
//!
//! What shows is decided in `ui::vm::lock`; this file only draws it. The
//! place of the figure, the title and the name is the same in every state, and what
//! a state adds grows downwards from there, so nothing jumps when the
//! password field takes the button's place or an error appears. Their place
//! follows from the height of the window alone: the middle where the largest
//! state fits below it, else as far up as that state needs, and in a very
//! low window the figure is smaller. With the fonts of the app every state
//! fits into the smallest window at both text sizes. A notice at the foot can
//! take more than the figure gives, and then the title and the field stand
//! closer below it. A state that needs more than that takes the space above
//! the figure, and then the content scrolls, with a fade where it is cut.
//!
//! What is not about getting in stands in the strip at the bottom: the way
//! back at the left, Touch ID for this vault at the right.
//!
//! While macOS asks, and while the vault opens, there is neither a field nor
//! a button: the whole form leaves the focus order and the accessibility
//! tree, and one line says what is going on.

use std::path::Path;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::input::InputContentType;
use gpui_component::tooltip::Tooltip;

use crate::app::actions::{
    CancelUnlock, ForgetBiometric, OpenVaultSwitcher, SubmitBiometricUnlock,
    ToggleBiometricEnrollment,
};
use crate::tr;
use crate::ui::app_shell::{AppShell, LockScreen};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{
    Announcement, GONE, GROUND_MARGIN, fold, fold_above, gone_above,
};
use crate::ui::ds::components::{
    Button, CapsuleField, Ferris, FerrisMoment, LOCK_SCREEN_WIDTH, NoteTone, Switch, WakeUp,
    field_note, field_with_notes,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};
use crate::ui::vm::lock::{Ask, CostQuestion, Figure, KeyFile, PasswordField, Stage, Way};
use crate::ui::widgets::key_file::{key_file_notes, ways_on};
use crate::ui::widgets::secret_input::{Secret, SecretInput};
use crate::ui::windows::main::{Laid, STRIP};

/// How wide the content is, in points at text size 13.
const CONTENT_WIDTH: f32 = 440.0;
/// The one button.
pub(super) const BUTTON_WIDTH: f32 = 320.0;
/// The password field and everything that belongs to it.
const FIELD_WIDTH: f32 = 360.0;
/// Both of them while the button also allows a cost, which takes a longer
/// label.
const WIDTH_WITH_COST: f32 = CONTENT_WIDTH;
/// The strip at the bottom of the window with the two quiet buttons.
const FOOTER_HEIGHT: f32 = 64.0;
/// The height of the figure, the title, the name, the button and the second
/// way together: the content that stands in the middle of the window.
const RESTING_HEIGHT: f32 = 294.0;
/// The height of the largest state: the third wrong password with Caps Lock
/// on, or with a key file, and the space below it. Measured with the
/// fonts of the app, in both languages and at both text sizes. Each note takes
/// as few lines as it can: two points more, and the figure no longer stands in
/// the middle of the window as it first opens.
const TALLEST: f32 = 462.0;
/// The least space between the figure and the edge of the window.
const LEAST_ABOVE: f32 = dimension::SPACE_16;
/// The space above the title and above what a state adds, and the least of
/// each.
const OVER_TITLE: [f32; 2] = [dimension::SPACE_24, dimension::SPACE_8];
const OVER_ACTION: [f32; 2] = [dimension::SPACE_32, dimension::SPACE_12];
/// Room for the ring of a field that stands last.
const END: f32 = dimension::SPACE_16;
/// The figure where the window is too low for the full one: two thirds.
const SMALLEST_FIGURE: f32 = LOCK_SCREEN_WIDTH * 2.0 / 3.0;
/// How wide the figure is, measured by its height.
const FIGURE_RATIO: f32 = 1.25;

pub fn render(
    screen: LockScreen,
    shell: &AppShell,
    window: &mut Window,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let notice = shell.notice_on_the_lock_screen(window, cx);
    let place = place(notice.as_ref(), window);
    let figure = figure(&screen, shell, &place);
    let footer = footer(&screen, shell, cx);
    let vault = Some((&screen.vault, &screen.path));
    let heading = spoken_heading(screen.title.clone(), vault, false, cx);
    let action = match &screen.stage {
        Stage::Confirm(way) => pending(
            match way {
                Way::TouchId => tr!("lock.confirm.touch_id"),
                _ => tr!("lock.confirm.mac_password"),
            },
            cx,
        ),
        Stage::Opening => pending(tr!("lock.opening"), cx),
        Stage::Unusable { why, error } => {
            another_vault(why.clone(), error.clone(), screen.waits_for_the_file, cx)
        }
        Stage::Ask(ask) => match &ask.password {
            Some(field) => password_way(ask, field, &screen, shell, cx),
            None => one_button(ask, cx),
        },
    };
    let content = content(&place, figure, heading)
        .child(action)
        .id("lock-content")
        .debug_selector(|| "lock-content".into());
    frame()
        .bg(cx.ds().colors.bg_window.hsla)
        .child(scrolls(content, shell.lock_scroll(), window, cx))
        .child(footer)
        .children(notice.map(|notice| {
            div()
                .flex_none()
                .px(px(GROUND_MARGIN))
                .pb(px(GROUND_MARGIN))
                .child(notice.into_element())
        }))
        .into_any_element()
}

/// What Ferris does, in the box that he has in every state: the chest is always
/// at the same place in it, and what stands below never moves.
fn figure(screen: &LockScreen, shell: &AppShell, place: &Place) -> Div {
    let no = match screen.figure {
        Figure::Asleep => None,
        Figure::SaysNo => screen.no.as_ref(),
        Figure::Beside(snag) => {
            shell.ride().end();
            // What somebody set off here does not go on for another vault.
            let id = (ElementId::from("lock-ferris-beside"), screen.path.clone());
            let him = FerrisMoment::beside(id, snag)
                .width(place.figure)
                .covered(!screen.uncovered);
            return nobody(place).child(him);
        }
        Figure::Away => {
            shell.ride().end();
            return nobody(place);
        }
    };
    let him = if screen.uncovered {
        Ferris::breathing("lock-ferris")
    } else {
        if let Some(no) = no {
            no.end();
        }
        Ferris::asleep()
    };
    let him = him
        .noting(shell.breath())
        .after(shell.ride())
        .saying(no.cloned())
        .width(place.figure);
    nobody(place).child(him)
}

/// The place of the figure without him.
pub(super) fn nobody(place: &Place) -> Div {
    div()
        .debug_selector(|| "lock-figure".into())
        .flex_none()
        .w(u(place.figure))
        .h(u(place.figure / FIGURE_RATIO))
}

/// The screen once the vault is open, for the moment in which it fades over
/// the vault. A picture: it has no node, no button and no field. It stands as
/// far up as the screen before it, of which so much was `gone` above.
pub fn leaving(
    wake_up: &WakeUp,
    (words, vault): (&SharedString, &SharedString),
    gone: Pixels,
    shell: &AppShell,
    window: &Window,
    cx: &Context<AppShell>,
) -> AnyElement {
    let notice = shell.notice_on_the_lock_screen(window, cx);
    let place = place(notice.as_ref(), window);
    let words = heading(title(words.clone(), cx), Some(name(vault, false, cx)));
    let heading = wake_up.text(words, cx);
    let content = content(&place, wake_up.figure(place.figure, cx), heading);
    let ground = cx.ds().colors.bg_window.hsla;
    let surface = wake_up.ground(ground, cx);
    let scene = frame()
        .child(div().flex_none().h(u(STRIP)))
        .child(
            its_place()
                .overflow_hidden()
                .child(content.mt(-gone))
                .child(fold_above(surface, GONE, move || gone)),
        )
        .child(strip())
        // The slip lies under the sheet by now.
        .children(notice.map(|notice| div().flex_none().h(notice.height())));
    wake_up.over(ground, scene, window, cx)
}

/// The content above the strip.
pub(super) fn frame() -> Div {
    div().size_full().flex().flex_col()
}

/// What is left for the content between the bar and the strip.
fn its_place() -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
}

/// The `content` with room for the ring at its end. Where it is higher than
/// its place it scrolls, and a line at an edge fades there.
pub(super) fn scrolls(
    content: Stateful<Div>,
    scroll: &ScrollHandle,
    window: &Window,
    cx: &App,
) -> Div {
    let surface = cx.ds().colors.bg_window.hsla;
    let (above, below) = (scroll.clone(), scroll.clone());
    // The layout puts it on a pixel of the screen, which can be a little more.
    let end = u(END).to_pixels(window.rem_size()) + px(1.);
    let is_cut = move || below.max_offset().y + below.offset().y > end;
    its_place()
        .child(
            content
                .child(div().flex_none().h(u(END)))
                .overflow_y_scroll()
                .track_scroll(scroll),
        )
        .child(fold_above(surface, GONE, move || gone_above(&above)))
        .child(fold(surface, is_cut))
}

/// Where the figure and the title stand, in points at text size 13.
pub(super) struct Place {
    above: f32,
    least_above: f32,
    /// How wide the figure is.
    pub(super) figure: f32,
    over_title: f32,
    over_action: f32,
}

/// The place of the figure in this window, the same for every state. A notice
/// at the foot takes its room from the window.
pub(super) fn place(notice: Option<&Laid>, window: &Window) -> Place {
    let height = window.viewport_size().height - notice.map_or(px(0.), Laid::height);
    let height = height / u(1.0).to_pixels(window.rem_size());
    place_in(height, STRIP)
}

/// The same for a window that is this high, below a bar of this height.
fn place_in(height: f32, bar: f32) -> Place {
    let middle = (height - RESTING_HEIGHT) / 2.0 - bar;
    // What is left above the figure when the largest state stands below it.
    let room = height - bar - FOOTER_HEIGHT - TALLEST;
    let least_above = (LEAST_ABOVE - bar).max(0.0);
    let missing = (least_above - room).max(0.0);
    let figure = missing.min((LOCK_SCREEN_WIDTH - SMALLEST_FIGURE) / FIGURE_RATIO);
    let air = [OVER_TITLE, OVER_ACTION].map(|[most, least]| most - least);
    let closer = ((missing - figure) / (air[0] + air[1])).min(1.0);
    Place {
        above: middle.min(room + figure).max(least_above),
        least_above,
        figure: LOCK_SCREEN_WIDTH - figure * FIGURE_RATIO,
        over_title: OVER_TITLE[0] - closer * air[0],
        over_action: OVER_ACTION[0] - closer * air[1],
    }
}

/// The figure and the heading in their place. What a state adds follows.
pub(super) fn content(place: &Place, figure: impl IntoElement, heading: Div) -> Div {
    let space = |high| div().flex_none().h(u(high));
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .items_center()
        // Gives way first when a state needs more room than the window has.
        .child(div().h(u(place.above)).min_h(u(place.least_above)))
        .child(figure)
        .child(space(place.over_title))
        .child(heading)
        .child(space(place.over_action))
}

/// The title and the vault's name, as nodes. The name shows the path of its
/// file to the pointer that rests on it. Several names, of a lock that waits
/// for all of them, take as many lines as they need.
pub(super) fn spoken_heading(
    words: SharedString,
    vault: Option<(&SharedString, &SharedString)>,
    several: bool,
    cx: &Context<AppShell>,
) -> Div {
    let title = title(words.clone(), cx)
        .id("lock-title")
        .role(Role::Heading)
        .aria_label(words)
        .aria_level(1);
    let name = vault.map(|(vault, path)| {
        let path = path.clone();
        name(vault, several, cx)
            .id("lock-vault")
            .debug_selector(|| "lock-vault".into())
            .role(Role::Label)
            .aria_value(vault.clone())
            .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
    });
    heading(title, name)
}

fn title(words: SharedString, cx: &Context<AppShell>) -> Div {
    div()
        .debug_selector(|| format!("lock-title {words}"))
        .text_style(TextStyle::Display)
        .text_color(cx.ds().colors.text_primary.hsla)
        .child(words)
}

fn name(vault: &SharedString, several: bool, cx: &Context<AppShell>) -> Div {
    div()
        .max_w(u(CONTENT_WIDTH))
        .when(several, |this| this.text_center())
        .when(!several, |this| this.truncate())
        .text_style(TextStyle::Body)
        .text_color(cx.ds().colors.text_secondary.hsla)
        .child(vault.clone())
}

/// A title can be wider than what stands below it: in a second line it would
/// push the button down.
fn heading(title: impl IntoElement, name: Option<impl IntoElement>) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .items_center()
        .text_center()
        .w_full()
        .gap(u(dimension::SPACE_8))
        .child(title)
        .children(name)
}

/// A centered column that never gives way to the space around it.
fn column(width: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .items_center()
        .w(u(width))
        .max_w_full()
}

/// What stands below the name.
pub(super) fn action() -> Div {
    column(CONTENT_WIDTH)
}

/// One line where the button was.
pub(super) fn pending(sentence: SharedString, cx: &Context<AppShell>) -> Div {
    action().child(
        div()
            .id("lock-pending")
            .debug_selector(|| "unlock-pending".into())
            .role(Role::Label)
            .aria_value(sentence.clone())
            .flex()
            .items_center()
            .h(u(dimension::HEIGHT_CAPSULE))
            .text_style(TextStyle::Body)
            .text_color(cx.ds().colors.text_primary.hsla)
            .child(sentence),
    )
}

/// The figure, the sentence and the one button, with the master password as
/// the quiet second way.
fn one_button(ask: &Ask, cx: &mut Context<AppShell>) -> Div {
    let allows_cost = ask.cost.is_some();
    action()
        .children(ask.cost.as_ref().map(|cost| cost_question(cost, cx)))
        .child(primary(
            dialog_button(ask.way, allows_cost, cx),
            if allows_cost {
                WIDTH_WITH_COST
            } else {
                BUTTON_WIDTH
            },
        ))
        .children(said(ask).map(|said| said_below([said], cx)))
        .children(ask.second.map(|_| {
            div().pt(u(dimension::SPACE_12)).child(
                Button::quiet("lock-use-password", Way::MasterPassword.second(allows_cost))
                    .on_click(cx.listener(|shell, _: &ClickEvent, window, cx| {
                        shell.show_password_field(window, cx);
                    })),
            )
        }))
        .children(
            ask.sensor_out_of_reach
                .then(|| aside("lock-sensor", tr!("lock.sensor_out_of_reach"), cx)),
        )
}

/// The button for a way that goes through a dialog of macOS.
fn dialog_button(way: Way, allows_cost: bool, cx: &mut Context<AppShell>) -> Button {
    Button::large("biometric-unlock", way.button(allows_cost))
        .when(way == Way::TouchId, |button| {
            button.icon(FpIcon::Fingerprint)
        })
        .default_button()
        .on_click(cx.listener(|_, _: &ClickEvent, window, cx| {
            window.dispatch_action(Box::new(SubmitBiometricUnlock), cx);
        }))
}

/// The one copper button, as wide as `width`.
fn primary(button: Button, width: f32) -> Div {
    div()
        .debug_selector(|| "unlock-submit".into())
        .flex()
        .flex_col()
        .w(u(width))
        .child(button)
}

fn password_way(
    ask: &Ask,
    field: &PasswordField,
    screen: &LockScreen,
    shell: &AppShell,
    cx: &mut Context<AppShell>,
) -> Div {
    let allows_cost = ask.cost.is_some();
    let send = Button::large("unlock-submit", Way::MasterPassword.button(allows_cost))
        .default_button()
        .on_click(cx.listener(|shell, _: &ClickEvent, window, cx| {
            shell.submit_password(window, cx);
        }));
    let width = if allows_cost {
        WIDTH_WITH_COST
    } else {
        FIELD_WIDTH
    };
    let capsule = CapsuleField::new(
        SecretInput::new(
            shell.password_input(),
            true,
            Some(InputContentType::Password),
        )
        .name(tr!("glossary.password.master"))
        .framed_elsewhere(),
    )
    .focused(screen.password_focused)
    .error(field.wrong)
    .shake(screen.shake)
    .action(send);

    action()
        .children(ask.cost.as_ref().map(|cost| cost_question(cost, cx)))
        .child(field_with_notes(
            div()
                .debug_selector(|| "unlock-submit".into())
                .w(u(width))
                .child(capsule),
            notes(ask, field, screen.key_file.as_deref(), shell, width, cx),
        ))
        .children(key_file_ways(field.key_file, shell, cx))
        .children(other_way(ask, cx))
        .children(
            ask.sensor_out_of_reach
                .then(|| aside("lock-sensor", tr!("lock.sensor_out_of_reach"), cx)),
        )
}

/// What the screen says about the last try: what went wrong, or calmly why
/// the vault is still locked although nothing did.
fn said(ask: &Ask) -> Option<Said> {
    let error = ask.error.clone();
    error
        .map(|error| ("lock-error", NoteTone::Error, error))
        .or_else(|| {
            let note = ask.note.clone()?;
            Some(("lock-note", NoteTone::Hint, note))
        })
}

/// The id of a sentence, how it looks, and the sentence.
pub(super) type Said = (&'static str, NoteTone, SharedString);

/// The sentences right below the password field, which is `width` wide. The
/// name of the key file that goes with it is the last of them, before one
/// that is about that file.
fn notes(
    ask: &Ask,
    field: &PasswordField,
    key_file: Option<&Path>,
    shell: &AppShell,
    width: f32,
    cx: &Context<AppShell>,
) -> Option<Div> {
    let error = said(ask)
        .filter(|_| !field.key_file_wrong)
        .map(|(id, tone, sentence)| field_note(id, tone, sentence, cx).into_any_element());
    let pasted = SecretInput::turned_away(shell.password_input(), Secret::Password, cx);
    // Nothing else happens after such a paste, so VoiceOver says it by itself.
    let heard = (pasted.clone()).map(|sentence| Announcement::new("lock-pasted-said", sentence));
    let pasted = pasted
        .map(|sentence| field_note("lock-pasted", NoteTone::Hint, sentence, cx).into_any_element());
    let written_down = field.written_down.then(|| {
        field_note("lock-hint", NoteTone::Hint, tr!("lock.written_down"), cx).into_any_element()
    });
    let maybe_damaged = (field.maybe_damaged())
        .map(|says| field_note("lock-damaged", NoteTone::Hint, says, cx).into_any_element());
    let caps_lock = field.caps_lock.then(|| {
        field_note("lock-caps", NoteTone::Attention, tr!("lock.caps_lock"), cx).into_any_element()
    });
    let others_can_read = field.others_can_read.then(|| {
        let says = tr!("lock.secure_input_refused");
        field_note("lock-shield", NoteTone::Attention, says, cx).into_any_element()
    });
    let wrong_file = ask.error.clone().filter(|_| field.key_file_wrong);
    let notes = [
        others_can_read,
        caps_lock,
        error,
        pasted,
        written_down,
        maybe_damaged,
    ];
    let notes = notes.into_iter().flatten();
    let notes: Vec<AnyElement> = notes
        .chain(key_file_notes(key_file, wrong_file, cx))
        .collect();
    (!notes.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(u(width))
            .pt(u(dimension::SPACE_8))
            // In line with the text in the field above.
            .px(u(dimension::SPACE_16))
            .gap(u(dimension::SPACE_8))
            .children(notes)
            .children(heard)
    })
}

/// The quiet buttons about the key file: the one that asks for it, or below
/// the name of one the way to another and the way without it.
fn key_file_ways(
    shown: KeyFile,
    shell: &AppShell,
    cx: &mut Context<AppShell>,
) -> Option<impl IntoElement> {
    let chooses = |says, cx: &mut Context<AppShell>| {
        Button::quiet("lock-use-key-file", says).on_click(cx.listener(
            |shell, _: &ClickEvent, window, cx| {
                shell.choose_a_key_file(window, cx);
            },
        ))
    };
    let ways = match shown {
        KeyFile::Hidden => return None,
        KeyFile::Offered => chooses(tr!("lock.key_file.use"), cx).into_any_element(),
        KeyFile::Named => {
            let without = Button::quiet("lock-no-key-file", tr!("lock.key_file.without")).on_click(
                cx.listener(|shell, _: &ClickEvent, window, cx| {
                    shell.use_key_file(None, window, cx);
                }),
            );
            let another = chooses(tr!("lock.key_file.another_key_file"), cx);
            ways_on(another.shows(tr!("lock.key_file.another")), without).into_any_element()
        }
    };
    let below = div()
        .flex_none()
        .max_w_full()
        .pt(u(dimension::SPACE_12))
        .track_focus(shell.key_file_ways())
        // A click leaves the caret in the password field.
        .capture_any_mouse_down(|_, window, _| window.prevent_default());
    Some(below.child(ways))
}

/// The quiet button for the other way in.
fn other_way(ask: &Ask, cx: &mut Context<AppShell>) -> Option<Div> {
    let way = ask.second?;
    let button = Button::quiet("biometric-unlock", way.second(ask.cost.is_some())).on_click(
        cx.listener(|_, _: &ClickEvent, window, cx| {
            window.dispatch_action(Box::new(SubmitBiometricUnlock), cx);
        }),
    );
    Some(div().flex_none().pt(u(dimension::SPACE_12)).child(button))
}

/// Stores the password for Touch ID once it has opened the vault.
///
/// The honest version of what that does: the master password goes into the
/// login keychain, and macOS guards it with the keychain's own access
/// control, not with the Touch ID prompt, which runs inside FerrisPass.
/// `security-framework` exposes no way to attach a `SecAccess` list to a
/// generic password item, so tightening this needs hand-written Core
/// Foundation FFI around the most sensitive secret in the app. Until that is
/// written and reviewed on its own, the user gets to know the trade before
/// they take it.
fn touch_id_switch(on: bool, shell: &AppShell, cx: &mut Context<AppShell>) -> Switch {
    Switch::new("biometric-enrol-toggle", tr!("lock.touch_id.enable"))
        .checked(on)
        .track_focus(shell.lock_switch())
        .note(tr!("lock.touch_id.stores"))
        .on_change(cx.listener(|_, _: &bool, window, cx| {
            window.dispatch_action(Box::new(ToggleBiometricEnrollment), cx);
        }))
}

/// What the button allows, before it is pressed. The limit exists so that a
/// file changed by a sync cannot stall the app; a vault someone set up that
/// way is fine, so this explains the wait instead of refusing it.
fn cost_question(cost: &CostQuestion, cx: &Context<AppShell>) -> Div {
    let colors = cx.ds().colors;
    let line = |id: &'static str, text: &SharedString| {
        div()
            .id(id)
            .role(Role::Label)
            .aria_value(text.clone())
            .text_center()
            .child(text.clone())
    };
    column(FIELD_WIDTH)
        .pb(u(dimension::SPACE_20))
        .gap(u(dimension::SPACE_4))
        .child(
            line("lock-cost", &cost.sentence)
                .debug_selector(|| "lock-cost".into())
                .text_style(TextStyle::Headline)
                .text_color(colors.text_primary.hsla),
        )
        .child(
            line("lock-cost-exact", &cost.exact)
                .text_style(TextStyle::Callout)
                .text_color(colors.text_secondary.hsla),
        )
        .child(
            line("lock-cost-settings", &cost.settings)
                .text_style(TextStyle::Callout)
                .text_color(colors.text_secondary.hsla),
        )
}

/// The vault itself is what does not work: why, and one button. A file that is
/// not there can be back by now, so there is a second look at it. What came of
/// that stands below, where it moves neither button.
fn another_vault(
    why: SharedString,
    error: Option<SharedString>,
    waits_for_the_file: bool,
    cx: &mut Context<AppShell>,
) -> Div {
    action()
        .child(said_above([("lock-unusable", NoteTone::Error, why)], cx))
        .child(primary(
            Button::large("lock-choose-vault", tr!("lock.choose_vault")).on_click(cx.listener(
                |_, _: &ClickEvent, window, cx| {
                    window.dispatch_action(Box::new(OpenVaultSwitcher), cx);
                },
            )),
            BUTTON_WIDTH,
        ))
        .when(waits_for_the_file, |this| {
            let look_again = Button::quiet("lock-look-again", tr!("lock.look_again")).on_click(
                cx.listener(|shell, _: &ClickEvent, window, cx| shell.look_again(window, cx)),
            );
            this.child(div().pt(u(dimension::SPACE_12)).child(look_again))
        })
        .children(error.map(|error| said_below([("lock-error", NoteTone::Error, error)], cx)))
}

/// What there is to say, in the middle below the button. Two sentences begin
/// at the same edge.
pub(super) fn said_below(said: impl IntoIterator<Item = Said>, cx: &Context<AppShell>) -> Div {
    said_beside(said, cx).pt(u(dimension::SPACE_12))
}

/// The same above the button, for what somebody has to know before they press
/// it.
pub(super) fn said_above(said: impl IntoIterator<Item = Said>, cx: &Context<AppShell>) -> Div {
    said_beside(said, cx).pb(u(dimension::SPACE_20))
}

fn said_beside(said: impl IntoIterator<Item = Said>, cx: &Context<AppShell>) -> Div {
    column(BUTTON_WIDTH).child(
        div()
            .flex()
            .flex_col()
            .max_w_full()
            .gap(u(dimension::SPACE_8))
            .children(
                said.into_iter()
                    .map(|(id, tone, sentence)| field_note(id, tone, sentence, cx)),
            ),
    )
}

/// A quiet sentence that explains and asks for nothing.
fn aside(id: &'static str, sentence: SharedString, cx: &Context<AppShell>) -> Div {
    // Narrower than the field, so that it breaks in the middle.
    column(BUTTON_WIDTH).pt(u(dimension::SPACE_24)).child(
        div()
            .id(id)
            .role(Role::Label)
            .aria_value(sentence.clone())
            .text_center()
            .text_style(TextStyle::Callout)
            .text_color(cx.ds().colors.text_secondary.hsla)
            .child(sentence),
    )
}

/// The strip at the bottom of the window. It keeps its place while it is
/// empty, so the content above it does not move either.
pub(super) fn strip() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .w_full()
        .h(u(FOOTER_HEIGHT))
        .px(u(dimension::SPACE_16))
}

/// The way out at the left, and Touch ID for this vault at the right: the
/// switch that stores the password for it, or the button that undoes that.
/// An enrolment can go while the sensor cannot be reached, so the button is
/// there then too. Empty while macOS asks and while the vault opens.
fn footer(screen: &LockScreen, shell: &AppShell, cx: &mut Context<AppShell>) -> Div {
    let offers_touch_id = match &screen.stage {
        Stage::Ask(ask) => ask.password.is_some_and(|field| field.offers_touch_id),
        Stage::Unusable { .. } => false,
        Stage::Confirm(_) | Stage::Opening => return strip(),
    };
    // What Escape does: back to a vault that is still open, back to the screen
    // where unsaved changes wait and can be discarded, or to the list of
    // vaults. A vault that can't be opened has the list as its one button.
    let state = shell.state().read(cx);
    let leads_back = !state.unlocked_paths().is_empty() || state.changes_wait_behind_the_lock();
    let leaves_for = if leads_back {
        Some(tr!("common.back"))
    } else if matches!(screen.stage, Stage::Unusable { .. }) {
        None
    } else {
        Some(tr!("lock.choose_vault"))
    };
    strip()
        .child(div().children(leaves_for.map(|label| {
            Button::quiet("cancel-unlock", label).on_click(cx.listener(
                |_, _: &ClickEvent, window, cx| {
                    window.dispatch_action(Box::new(CancelUnlock), cx);
                },
            ))
        })))
        .when(screen.enrolled, |this| {
            this.child(
                Button::quiet("biometric-forget", tr!("lock.touch_id.forget")).on_click(
                    cx.listener(|_, _: &ClickEvent, window, cx| {
                        window.dispatch_action(Box::new(ForgetBiometric), cx);
                    }),
                ),
            )
        })
        .when(offers_touch_id, |this| {
            this.child(
                div()
                    // The label of a quiet button is this far from its edge.
                    .pr(u(dimension::SPACE_12))
                    // A click on it leaves the caret in the password field.
                    .capture_any_mouse_down(|_, window, _| window.prevent_default())
                    .child(touch_id_switch(screen.enrolment_pending, shell, cx)),
            )
        })
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::app::unlock::failure::UnlockFailure;
    use crate::ui::ds::components::probe;
    use crate::ui::ds::tokens::{TEXT_SIZE_LARGE, TEXT_SIZE_STANDARD};
    use crate::ui::vm::lock::{
        Facts,
        tests::{ask, facts},
    };

    /// The layout puts every part on a pixel of the screen, so the room at the
    /// end can be a little higher than it says. There is a fade only over
    /// something that is cut.
    #[gpui::test]
    fn the_fade_is_only_over_what_is_cut(cx: &mut TestAppContext) {
        let looks = [TEXT_SIZE_STANDARD, TEXT_SIZE_LARGE]
            .into_iter()
            .flat_map(|text| [(text, 1.0), (text, 2.0)]);
        for (text, scale) in looks {
            let mut seen = [0; 2];
            for step in 0..60 {
                let parts = [33.3, 41.9].map(|high| high * text / TEXT_SIZE_STANDARD);
                let high = parts.iter().sum::<f32>() - 15.0 + step as f32 * 0.5;
                let scroll = ScrollHandle::new();
                let cx = probe::window(cx, move |window, cx| {
                    window.set_rem_size(px(text));
                    let [first, last] = parts.map(|high| div().flex_none().h(px(high)));
                    let content = div()
                        .id("content")
                        .child(first)
                        .child(last.debug_selector(|| "last".into()));
                    div()
                        .flex()
                        .flex_col()
                        .h(px(high))
                        .debug_selector(|| "all".into())
                        .child(scrolls(content, &scroll, window, cx))
                        .into_any_element()
                });
                cx.simulate_scale_factor_change(scale);
                cx.run_until_parked();
                let [last, all] = ["last", "all"].map(|it| cx.debug_bounds(it).expect(it));
                let cut = f32::from(last.bottom() - all.bottom());
                let fades = cx.update(|window, _| {
                    let quads = window.painted_quads();
                    let high = u(crate::ui::ds::components::main_window::FOLD);
                    let high = f32::from(high.to_pixels(window.rem_size())) * scale;
                    quads
                        .iter()
                        .any(|it| (it.bounds.size.height.0 - high).abs() < 1.0)
                });
                let about = format!("{cut} are cut of {high} at {text} points and {scale}");
                if cut <= 0.0 {
                    assert!(!fades, "{about}");
                    seen[0] += 1;
                } else if cut > 1.5 {
                    assert!(fades, "{about}");
                    seen[1] += 1;
                }
            }
            assert!(seen.iter().all(|seen| *seen > 5), "{seen:?}");
        }
    }

    /// The space above gives way first, then the figure, then the space below
    /// it. The largest state fits until all of them are at their least. A bar
    /// above the screen does not move the figure in the window.
    #[test]
    fn a_low_window_takes_the_space_in_turn() {
        let fixed = TALLEST - LOCK_SCREEN_WIDTH / FIGURE_RATIO - OVER_TITLE[0] - OVER_ACTION[0];
        let mut ways = [0; 4];
        for (height, bar) in (300..900).flat_map(|height| [(height, 0.0), (height, STRIP)]) {
            let place = place_in(height as f32, bar);
            let is_low = place.above <= place.least_above;
            let is_small = place.figure <= SMALLEST_FIGURE + 0.01;
            let is_close = place.over_title <= OVER_TITLE[1] + 0.01;
            if !is_low {
                let stands = place_in(height as f32, 0.0).above;
                assert!((bar + place.above - stands).abs() < 0.01, "{height}");
            }
            assert_eq!(is_close, place.over_action <= OVER_ACTION[1] + 0.01);
            assert!(is_low || place.figure == LOCK_SCREEN_WIDTH, "{height}");
            assert!(is_small || place.over_title == OVER_TITLE[0], "{height}");
            assert!(is_small || place.over_action == OVER_ACTION[0], "{height}");
            let space = place.above + place.over_title + place.over_action;
            let needs = bar + space + place.figure / FIGURE_RATIO + fixed + FOOTER_HEIGHT;
            assert!(
                is_close || needs < height as f32 + 0.01,
                "{height}: {needs}"
            );
            ways[usize::from(is_low) + usize::from(is_small) + usize::from(is_close)] += 1;
        }
        assert!(ways.iter().all(|heights| *heights > 9), "{ways:?}");
    }

    /// Changes that were saved meanwhile are good news, so the sentence has
    /// neither the color nor the glyph of an error.
    #[test]
    fn what_was_saved_meanwhile_is_said_as_a_hint() {
        let after = |failure| {
            let ask = ask(&Facts {
                failure: Some(failure),
                ..facts()
            });
            said(&ask).map(|(id, tone, _)| (id, tone))
        };
        assert_eq!(
            after(UnlockFailure::SavedMeanwhile),
            Some(("lock-note", NoteTone::Hint))
        );
        assert_eq!(
            after(UnlockFailure::Unreadable),
            Some(("lock-error", NoteTone::Error))
        );
    }
}
