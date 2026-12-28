//! The field card: one value of the selected entry in the preview of the
//! quick panel, and the way to copy it.
//!
//! A card has two lines, the label with the keys that copy the value, and
//! the value. There is one for each of the four values: the user name, the
//! password as twelve dots, the one-time code as dots with its ring and the
//! seconds left, and the address. The whole card is the button that copies.
//! The glyph at its end says so and turns into a tick after a copy; it is
//! drawn on the card and is no button of its own, so there is one stop for
//! Tab and one node for VoiceOver.
//!
//! The card never holds a secret. [`FieldCard::password`] and
//! [`FieldCard::code`] take no value, so there is nothing here that could
//! reach the screen, the accessibility tree or a log. An address shows where
//! it leads: its host stays in view, and what follows it is cut off first. It
//! can carry a
//! password of its own (`https://user:password@host`); the card leaves that
//! out of what it shows and says, also when the password holds a character
//! that should have been escaped.
//!
//! VoiceOver hears a button named after what it copies, such as "Copy user
//! name", with the user name or the address as its value. The password is
//! described as hidden, the one-time code with the time it has left.
//!
//! The keys are the caller's to say, [`FieldCard::shortcut`]: the card binds
//! none. It does not copy either; the handler hands the value to the
//! clipboard service. That a copy shows is a state the caller sets,
//! [`CopyState`]: for `motion::HOLD_COPY_FLASH` the card stands on
//! `flash_copy_bg`, with every word in `text_primary`, and then the tick stays
//! for a while. The color switches, nothing fades and nothing moves.

use std::net::Ipv6Addr;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement as _, IntoElement, Keystroke,
    ParentElement as _, RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, accesskit, div, prelude::FluentBuilder as _, px,
};
use gpui_component::Icon;

use super::button::{ClickHandler, voiceover_press};
use super::fitted_text::{FittedText, GivesWay};
use super::focus_ring::{Outline, keyboard_focus_ring};
use super::keycap::{keys_text, parse_keys};
use super::otp::{MASKED_CODE, announced_seconds, ring_canvas, seconds_color, seconds_text};
use super::secret_field::{MASK, copy_glyph};
use super::{AccessibilityId, CopyState, OtpSize};
use crate::domain::shows_nothing;
use crate::domain::web_address::{as_browsers_read_it, leads_to_a_host, read, with_two_slashes};
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// Between the label and the keys.
const SEPARATOR: &str = " · ";

/// The size of the glyph at the end, in points.
const GLYPH: f32 = 16.0;

/// The opacity of a card held down.
const PRESSED_OPACITY: f32 = 0.85;

/// What a card shows.
#[derive(Clone)]
enum Field {
    User(SharedString),
    Password,
    Code {
        remaining: Duration,
        period: Duration,
    },
    /// The code is about to end, and the next one, which starts in this many
    /// seconds, is copied then.
    NextCode(u64),
    Address(SharedString),
}

impl Field {
    fn label(&self) -> SharedString {
        match self {
            Self::User(_) => tr!("quick.preview.user_name"),
            Self::Password => tr!("quick.preview.password"),
            Self::Code { .. } | Self::NextCode(_) => tr!("glossary.one_time_code"),
            Self::Address(_) => tr!("quick.preview.address"),
        }
    }

    /// The name of the button: the word of the command it runs.
    fn name(&self) -> SharedString {
        match self {
            Self::User(_) => tr!("action.copy_username.label"),
            Self::Password => tr!("action.copy_password.label"),
            Self::Code { .. } | Self::NextCode(_) => tr!("action.copy_code.label"),
            Self::Address(_) => tr!("action.copy_url.label"),
        }
    }

    fn accessible_value(&self) -> Option<SharedString> {
        match self {
            Self::User(value) | Self::Address(value) => Some(value.clone()),
            Self::Password | Self::Code { .. } | Self::NextCode(_) => None,
        }
    }

    fn description(&self) -> Option<SharedString> {
        match self {
            Self::User(_) | Self::Address(_) => None,
            Self::Password => Some(tr!("a11y.hidden")),
            Self::Code { remaining, .. } => Some(tr!(
                "a11y.one_time_code_expires",
                seconds = announced_seconds(*remaining)
            )),
            Self::NextCode(seconds) => Some(tr!("quick.preview.code_next_in", seconds = seconds)),
        }
    }

    /// The second line.
    fn value(self, copied: CopyState, colors: &'static ColorSet) -> AnyElement {
        let line = || {
            div()
                .debug_selector(|| "fp-field-card-value".into())
                .flex()
                .items_center()
                .min_w(px(0.))
                .h(u(VALUE_LINE))
                .text_color(colors.text_primary.hsla)
        };
        // A user name shows its start and its end: a number at its end is
        // often what tells two of them apart. One that is an address loses its
        // end, since the person stands at its start. The host of an address
        // shows both ends too, since its end says where it leads.
        let both_ends = |value: SharedString, gives: Option<GivesWay>| {
            div().min_w(px(0.)).child(FittedText::new(value, gives))
        };
        match self {
            Self::User(value) => {
                let address = GivesWay::user(&value, 0);
                line()
                    .text_style(TextStyle::Body)
                    .child(both_ends(value, address))
                    .into_any_element()
            }
            // What follows the host gives way first, down to its ellipsis.
            Self::Address(value) => {
                let (host, rest) = host_and_rest(&value);
                line()
                    .text_style(TextStyle::Body)
                    .child(
                        both_ends(host.to_string().into(), None)
                            .debug_selector(|| "fp-field-card-host".into()),
                    )
                    .children((!rest.is_empty()).then(|| {
                        let mut rest = div()
                            .min_w(u(ELLIPSIS))
                            .truncate()
                            .child(SharedString::from(rest.to_string()));
                        rest.style().flex_shrink = Some(GIVES_WAY);
                        rest
                    }))
                    .into_any_element()
            }
            Self::NextCode(seconds) => line()
                .debug_selector(|| "fp-field-card-next-code".into())
                .text_style(TextStyle::Body)
                .font_features(tabular_figures())
                .child(tr!("quick.preview.code_next_in", seconds = seconds))
                .into_any_element(),
            Self::Password => dots(line(), copied, colors).into_any_element(),
            Self::Code { remaining, period } => line()
                .gap(u(dimension::SPACE_8))
                .child(
                    div()
                        .flex_none()
                        .text_style(TextStyle::Secret)
                        .child(MASKED_CODE),
                )
                .child(ring_canvas(
                    remaining,
                    period,
                    OtpSize::Row16.diameter(),
                    colors,
                ))
                .child(seconds(remaining, copied, colors))
                .into_any_element(),
        }
    }
}

/// The dots for the password, in `line`.
fn dots(line: Div, copied: CopyState, colors: &ColorSet) -> Div {
    line.text_style(TextStyle::Secret)
        .text_color(copied.ink(colors.text_secondary.hsla, colors))
        .child(MASK)
}

/// How long the one-time code lasts, next to its ring.
fn seconds(remaining: Duration, copied: CopyState, colors: &ColorSet) -> Div {
    div()
        .flex_none()
        .text_style(TextStyle::Callout)
        .font_features(tabular_figures())
        .text_color(copied.ink(seconds_color(remaining, colors), colors))
        .child(seconds_text(remaining))
}

/// The height of the second line, the same for text, dots and ring, so that
/// all cards are equally high.
const VALUE_LINE: f32 = 20.0;

/// The room an ellipsis takes, in points.
const ELLIPSIS: f32 = 12.0;

/// How much sooner than its host the rest of an address gives way. So large
/// that the host loses nothing while the rest has room to give.
const GIVES_WAY: f32 = 1_000_000.;

/// `address` as its card shows it, the host and what follows it. `https://`
/// is what an address has unless it says otherwise, so only another scheme
/// shows, and a slash with nothing behind it does not.
fn host_and_rest(address: &str) -> (&str, &str) {
    const USUAL: &str = "https://";
    let usual = address
        .get(..USUAL.len())
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case(USUAL));
    let shown = if usual && address.len() > USUAL.len() {
        &address[USUAL.len()..]
    } else {
        address
    };
    let scheme = scheme_length(shown);
    let start = scheme + slashes(&shown[scheme..]);
    let browsed = opens_in_a_browser(&shown[..scheme]);
    let end = shown[start..]
        .find(|c| ends_the_host(c, browsed))
        .map_or(shown.len(), |at| start + at);
    let (host, rest) = shown.split_at(end);
    (host, if rest == "/" { "" } else { rest })
}

/// What stands for the end of an address that is not shown.
const LEFT_OUT: &str = "\u{2026}";

/// `address` without a password in front of its host, and without what stands
/// in front of it all and shows nothing ([`shows_nothing`]). An address of a
/// website has the slashes a browser reads in it ([`as_browsers_read_it`]). The
/// rest stays as the entry has it.
///
/// A password typed by hand can hold a character that ends the host in an
/// address, as in `https://nora:ge/heim@host.example`. Nothing opens that
/// ([`leads_to_a_host`]), so the last `@` ends the password. When something
/// opens the address and it still has an `@` further on, nobody can say whether
/// the password goes on up to there. Then the host it opens at is shown, since
/// another one would be a lie, and the rest is left out. So is a port: in
/// `https://nora:2026/heim@host.example` it is how the password starts.
///
/// A backslash ends the host for a browser, but not in an address such as
/// `smb://CORP\nora:geheim@files.example` or in one without a scheme, and
/// someone who types a domain in front of the user name means the same in any
/// address.
///
/// Of an address that nobody can read whole ([`read`]) nothing is shown: what
/// looks like its host may be a part of the login.
pub fn without_password(address: &str) -> String {
    match read(address) {
        Ok(address) => {
            let shown = without_password_in(&with_two_slashes(address));
            as_browsers_read_it(&shown).into_owned()
        }
        Err(_) => LEFT_OUT.to_string(),
    }
}

fn without_password_in(address: &str) -> String {
    let scheme = scheme_length(address);
    let start = scheme + slashes(&address[scheme..]);
    let rest = &address[start..];
    let ends = |browsed| {
        rest.find(|c| ends_the_host(c, browsed))
            .unwrap_or(rest.len())
    };
    let unchanged = || address.to_string();
    let Some(last) = rest.rfind('@') else {
        return unchanged();
    };
    let Some(colon) = rest[..last].find(':').filter(|colon| *colon < ends(false)) else {
        return unchanged();
    };
    let user = &address[..start + colon];
    let end = ends(opens_in_a_browser(&address[..scheme]));
    let (host, path) = rest.split_at(end);
    // The colon is behind the host the browser goes to: `CORP\nora:geheim`.
    if colon > end {
        return format!("{}{LEFT_OUT}", &address[..start + end]);
    }
    if !leads_to_a_host(address) {
        return format!("{user}{}", &rest[last..]);
    }
    let at = host.rfind('@').filter(|at| colon < *at);
    let (login, host) = match at {
        Some(at) => (format!("{user}@"), &host[at + 1..]),
        None => (address[..start].to_string(), host),
    };
    if at.is_some() && !path.contains('@') {
        return format!("{login}{host}{path}");
    }
    // The last `@` is behind the host. What follows the first colon is the port
    // or a password, which can have colons and brackets of its own. The colons
    // of an IPv6 address are neither.
    let name = host
        .strip_prefix('[')
        .and_then(|host| host.split_once(']'))
        .filter(|(name, _)| name.parse::<Ipv6Addr>().is_ok())
        .map_or(0, |(name, _)| name.len() + 1);
    match host[name..].find(':') {
        Some(port) => format!("{login}{}{LEFT_OUT}", &host[..name + port]),
        None if at.is_some() => format!("{login}{host}{LEFT_OUT}"),
        None => unchanged(),
    }
}

/// How much of `text` the slashes in front of a host take.
fn slashes(text: &str) -> usize {
    let host = text.trim_start_matches(|c| matches!(c, '/' | '\\') || shows_nothing(c));
    text.len() - host.len()
}

/// Whether `c` ends the host of an address, one that opens in a browser when
/// it is `browsed`.
fn ends_the_host(c: char, browsed: bool) -> bool {
    matches!(c, '/' | '?' | '#') || (browsed && c == '\\')
}

/// Whether `scheme`, with its `://`, is one of the web, for which a browser
/// takes a backslash for a slash. An address without a scheme opens as https,
/// but not when a backslash is in front of its first slash ([`website`]), so
/// there it ends nothing.
///
/// [`website`]: crate::domain::web_address::website
fn opens_in_a_browser(scheme: &str) -> bool {
    ["http://", "https://", "ws://", "wss://", "ftp://"]
        .iter()
        .any(|web| scheme.eq_ignore_ascii_case(web))
}

/// How much of `address` its scheme takes with the `://` after it, 0 without
/// one. `nora:x://y@host` has none: a colon is no part of a scheme. Nor has
/// `://y/x@host`, where a password follows no user: a scheme starts with a
/// letter.
fn scheme_length(address: &str) -> usize {
    let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    match address.find("://") {
        Some(at)
            if address.starts_with(|c: char| c.is_ascii_alphabetic())
                && address[..at].chars().all(is_part) =>
        {
            at + 3
        }
        _ => 0,
    }
}

/// One value of an entry, copied with a click anywhere on it.
#[derive(Clone, IntoElement)]
pub struct FieldCard {
    id: ElementId,
    field: Field,
    keys: Vec<Keystroke>,
    copied: CopyState,
    on_copy: Option<ClickHandler>,
    accessibility_id: Option<AccessibilityId>,
}

impl FieldCard {
    pub fn user(id: impl Into<ElementId>, user: impl Into<SharedString>) -> Self {
        Self::new(id, Field::User(user.into()))
    }

    /// The password, always twelve dots. The card does not take it.
    pub fn password(id: impl Into<ElementId>) -> Self {
        Self::new(id, Field::Password)
    }

    /// The one-time code with `remaining` of `period` left. The card does
    /// not take the code. It keeps no timer: the caller draws it again.
    pub fn code(id: impl Into<ElementId>, remaining: Duration, period: Duration) -> Self {
        Self::new(id, Field::Code { remaining, period })
    }

    /// In place of [`FieldCard::code`] while the copy waits for the next
    /// code, which starts in `seconds`.
    pub fn next_code(id: impl Into<ElementId>, seconds: u64) -> Self {
        Self::new(id, Field::NextCode(seconds))
    }

    /// The address as the entry has it, but for a password in it.
    pub fn address(id: impl Into<ElementId>, address: &str) -> Self {
        Self::new(id, Field::Address(without_password(address).into()))
    }

    fn new(id: impl Into<ElementId>, field: Field) -> Self {
        Self {
            id: id.into(),
            field,
            keys: Vec::new(),
            copied: CopyState::Idle,
            on_copy: None,
            accessibility_id: None,
        }
    }

    /// The keys that copy the value, after the label, as a GPUI key string
    /// such as `cmd-c`. Take them from the command table.
    pub fn shortcut(mut self, keys: &str) -> Self {
        self.keys = parse_keys(keys);
        self
    }

    pub fn copied(mut self, copied: CopyState) -> Self {
        self.copied = copied;
        self
    }

    /// Runs for a click anywhere on the card, for Space or Return while it
    /// has focus, and for VoiceOver's press. Without it the card only shows
    /// its value: it has no glyph, takes no focus and writes no node.
    pub fn on_copy(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_copy = Some(Rc::new(handler));
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.accessibility_id = Some(id);
        self
    }

    /// The first line: the label, then the keys.
    fn first_line(&self) -> SharedString {
        let label = self.field.label();
        if self.keys.is_empty() {
            return label;
        }
        format!("{label}{SEPARATOR}{}", keys_text(&self.keys)).into()
    }

    /// The first line as it is drawn.
    fn label(&self, colors: &ColorSet) -> Div {
        div()
            .debug_selector(|| "fp-field-card-label".into())
            .truncate()
            .text_style(TextStyle::Caption)
            .text_color(self.copied.ink(colors.text_tertiary.hsla, colors))
            .child(self.first_line())
    }

    /// The box with its colors, before it is a button.
    fn surface(&self, colors: &ColorSet) -> Div {
        let flash = self.copied == CopyState::Flash;
        div()
            .debug_selector(|| "fp-field-card".into())
            .relative()
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_8))
            .w_full()
            .px(u(dimension::SPACE_12))
            .py(u(dimension::SPACE_8))
            .rounded(px(dimension::RADIUS_MD))
            .border_1()
            .border_color(colors.card_border.hsla)
            .bg(if flash {
                colors.flash_copy_bg.hsla
            } else {
                colors.card_bg.hsla
            })
    }

    /// The card as a button that runs `handler`.
    fn button(
        &self,
        handler: ClickHandler,
        window: &mut Window,
        cx: &mut App,
    ) -> (Stateful<Div>, Option<Div>) {
        let colors = cx.ds().colors;
        let focus = window
            .use_keyed_state((self.id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let ring = keyboard_focus_ring(focus.is_focused(window), Outline::Rounded, window, cx);
        let (hover, edge) = (colors.card_hover_bg.hsla, colors.card_hover_border.hsla);
        let button = self
            .surface(colors)
            .id(self.id.clone())
            .role(Role::Button)
            .aria_label(self.field.name())
            .when_some(self.field.accessible_value(), |this, value| {
                this.aria_value(value)
            })
            .when_some(self.field.description(), |this, text| {
                this.aria_description(text)
            })
            .when(!self.keys.is_empty(), |this| {
                this.aria_keyshortcuts(keys_text(&self.keys))
            })
            .track_focus(&focus.tab_stop(true))
            .cursor_pointer()
            // The flash stays whole under the pointer that made the copy.
            .when(self.copied != CopyState::Flash, |this| {
                this.hover(move |style| style.bg(hover).border_color(edge))
                    .active(|style| style.opacity(PRESSED_OPACITY))
            })
            .on_aid_action(accesskit::Action::Click, voiceover_press(handler.clone()))
            .on_click(move |event, window, cx| handler(event, window, cx));
        let button = match &self.accessibility_id {
            Some(id) => id.apply(button),
            None => button,
        };
        (button, ring)
    }

    /// The glyph at the end: copy, or a tick right after a copy.
    fn glyph(&self, colors: &ColorSet) -> Icon {
        let color = match self.copied {
            CopyState::Idle => colors.text_secondary,
            CopyState::Flash | CopyState::Check => colors.status_ok_text,
        };
        Icon::new(copy_glyph(self.copied))
            .size(u(GLYPH))
            .text_color(color.hsla)
    }
}

#[cfg(test)]
impl FieldCard {
    /// The card's own node, the button, as the tests read it.
    pub(crate) fn node(&self, window: &mut Window, cx: &mut App) -> gpui::accesskit::Node {
        let handler = self.on_copy.clone().expect("a card that copies");
        super::probe::node(self.button(handler, window, cx).0).1
    }
}

impl RenderOnce for FieldCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let lines = div()
            .flex()
            .flex_col()
            .gap(u(dimension::SPACE_2))
            .flex_1()
            .min_w(px(0.))
            .child(self.label(colors));
        match self.on_copy.clone() {
            Some(handler) => {
                let (button, ring) = self.button(handler, window, cx);
                let glyph = div()
                    .debug_selector(|| "fp-field-card-glyph".into())
                    .flex_none()
                    .child(self.glyph(colors));
                button
                    .child(lines.child(self.field.value(self.copied, colors)))
                    .child(glyph)
                    .children(ring)
                    .into_any_element()
            }
            None => self
                .surface(colors)
                .child(lines.child(self.field.value(self.copied, colors)))
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{Modifiers, Point, Rgba, TestAppContext, VisualTestContext};
    use proptest::collection::vec;
    use proptest::prelude::*;
    use proptest::sample::select;
    use url::Url;

    use super::super::probe;
    use super::*;
    use crate::domain::web_address::{parsed, to_open};
    use crate::ui::ds::tokens::contrast::{over, ratio};
    use crate::ui::ds::tokens::{LIGHT, Mode};

    const PERIOD: Duration = Duration::from_secs(30);

    type Build = fn() -> FieldCard;

    /// The four cards with their keys and a handler.
    const CARDS: [(&str, Build); 4] = [
        ("user", || {
            FieldCard::user("card", "n.weiss").shortcut("cmd-c")
        }),
        ("password", || {
            FieldCard::password("card").shortcut("cmd-shift-c")
        }),
        ("code", || {
            FieldCard::code("card", Duration::from_secs(12), PERIOD).shortcut("alt-cmd-c")
        }),
        ("address", || {
            FieldCard::address("card", "https://portal.example/login")
        }),
    ];

    /// What a card with a handler tells assistive technology: its role, its
    /// name, its value, its description, its keys and whether it has an id.
    #[gpui::test]
    fn a_card_is_one_button_named_after_what_it_copies(cx: &mut TestAppContext) {
        let expected = [
            ("Copy user name", Some("n.weiss"), None, Some("\u{2318}C")),
            (
                "Copy password",
                None,
                Some("hidden"),
                Some("\u{21e7}\u{2318}C"),
            ),
            (
                "Copy code",
                None,
                Some("One-time code, expires in 15 seconds"),
                Some("\u{2325}\u{2318}C"),
            ),
            (
                "Copy address",
                Some("https://portal.example/login"),
                None,
                None,
            ),
        ];
        for ((card, build), (name, value, description, keys)) in CARDS.into_iter().zip(expected) {
            let (role, node) = probe::in_frame(cx, move |window, cx| {
                let handler: ClickHandler = Rc::new(|_, _, _| {});
                probe::node(build().button(handler, window, cx).0)
            });
            assert_eq!(role, Some(Role::Button), "{card}");
            assert_eq!(node.label(), Some(name), "{card}");
            assert_eq!(node.value(), value, "{card}");
            assert_eq!(node.description(), description, "{card}");
            assert_eq!(node.keyboard_shortcut(), keys, "{card}");
        }
    }

    /// A password in an address reaches neither the screen nor the tree:
    /// the card is made without it.
    #[test]
    fn an_address_is_shown_without_a_password_in_it() {
        for (address, shown) in [
            (
                "https://portal.example/login",
                "https://portal.example/login",
            ),
            (
                "https://n.weiss:sp-test-7Qx@portal.example/login?a=b",
                "https://n.weiss@portal.example/login?a=b",
            ),
            (
                "n.weiss:sp-test-7Qx@portal.example",
                "n.weiss@portal.example",
            ),
            ("https://n:a@b:c@portal.example", "https://n@portal.example"),
            (
                "https://n.weiss@portal.example",
                "https://n.weiss@portal.example",
            ),
            (
                "https://portal.example:8443/@team:a",
                "https://portal.example\u{2026}",
            ),
            ("", ""),
            // A password typed by hand, with a character in it that ends the
            // host in an address.
            (
                "https://nora:ge/heim@host.example",
                "https://nora@host.example",
            ),
            (
                "https://nora:ge#heim@host.example",
                "https://nora@host.example",
            ),
            (
                "https://nora:ge?heim@host.example",
                "https://nora@host.example",
            ),
            ("nora:ge/heim@host.example", "nora@host.example"),
            ("nora:x://y@host.example", "nora@host.example"),
            ("://ge/heim@host.example", "@host.example"),
            (
                "https://nora:123456/7@host.example",
                "https://nora@host.example",
            ),
            // A browser opens these, and the password may go on after the
            // host it goes to.
            ("https://nora:/heim@host.example", "https://nora\u{2026}"),
            (
                "https://nora:ge@im/heim@host.example",
                "https://nora@im\u{2026}",
            ),
            (
                "https://nora:ge@portal.example/?mail=n@x.example",
                "https://nora@portal.example\u{2026}",
            ),
            // A port may be how a password starts, and a browser takes a
            // backslash for a slash.
            (
                "https://nora:2026/heim@host.example",
                "https://nora\u{2026}",
            ),
            (
                "https://nora:2026?heim@host.example",
                "https://nora\u{2026}",
            ),
            (
                "https://nora:2026\\ge/heim@host.example",
                "https://nora\u{2026}",
            ),
            (
                "https://nora:ge\\heim@host.example",
                "https://nora@host.example",
            ),
            (
                "https://n@x.example:8080/heim@host.example",
                "https://n@x.example\u{2026}",
            ),
            ("https://[::1]:8443/@team", "https://[::1]\u{2026}"),
            // Two slashes are what a browser reads behind the scheme, whatever
            // somebody typed, and a slash for each backslash after them.
            (
                "https:///nora:geheim@host.example",
                "https://nora@host.example",
            ),
            (
                "https://\\nora:geheim@host.example/x",
                "https://nora@host.example/x",
            ),
            (
                "https:\\\\nora:geheim@host.example\\x?a=\\b",
                "https://nora@host.example/x?a=\\b",
            ),
            (
                "https:nora:geheim@host.example",
                "https://nora@host.example",
            ),
            (
                "HTTP:\\\\portal.example\\team",
                "HTTP://portal.example/team",
            ),
            (
                "https:\\\\nora:2026\\heim@host.example",
                "https://nora\u{2026}",
            ),
            ("//nora:geheim@host.example", "//nora@host.example"),
            // A domain in front of the user name. A browser goes to the host
            // of that name.
            (
                "smb://CORP\\nora:geheim@files.example/team",
                "smb://CORP\\nora@files.example/team",
            ),
            (
                "smb://CORP\\nora:geheim@files.example/n@team",
                "smb://CORP\\nora@files.example\u{2026}",
            ),
            // No host has a backslash in its name where it ends none, and
            // macOS opens nothing with one of these signs in it.
            (
                "rdp://CORP\\nora:20/26@srv.example",
                "rdp://CORP\\nora@srv.example",
            ),
            (
                "smb://CORP\\nora:ge:he/im@files.example",
                "smb://CORP\\nora@files.example",
            ),
            (
                "smb://CORP\\nora:ge]he/im@files.example",
                "smb://CORP\\nora@files.example",
            ),
            (
                "smb://nora:p@x\\geheim/y@files.example",
                "smb://nora@files.example",
            ),
            (
                "smb://[::1]\\geheim/x@files.example",
                "smb://[@files.example",
            ),
            (
                "https://nora:p@ge{heim}/x@host.example",
                "https://nora@host.example",
            ),
            ("nora:p@ge\"heim?x@host.example", "nora@host.example"),
            // Two logins, one behind the other.
            (
                "smb://a:b@CORP\\nora:geheim/x@files.example",
                "smb://a@files.example",
            ),
            (
                "https://a:b@nora:2026/x@host.example",
                "https://a@nora\u{2026}",
            ),
            (
                "smb://a:b@[::1]:2026/x@files.example",
                "smb://a@[::1]\u{2026}",
            ),
            // No address of a computer is between these brackets.
            (
                "smb://[CORP\\nora:ge]he:im/x@files.example",
                "smb://[CORP\\nora@files.example",
            ),
            (
                "smb://[CORP\\nora:ge]he/im@files.example",
                "smb://[CORP\\nora@files.example",
            ),
            (
                "smb://[CORP@files\\nora:ge]he:im/x@files.example",
                "smb://[CORP@files\\nora@files.example",
            ),
            (
                "https://CORP\\nora:geheim@proxy.example",
                "https://CORP\u{2026}",
            ),
            // Without a scheme it opens nowhere, so the backslash ends no host.
            (
                "CORP\\nora:geheim@proxy.example",
                "CORP\\nora@proxy.example",
            ),
            ("nora:p@geheim\\x@host.example", "nora@host.example"),
            ("\\\\nora:p@geheim\\x@host.example", "\\\\nora@host.example"),
            ("nora:p@geheim\\x/y@host.example", "nora@host.example"),
            (
                "CORP\\nora:p@ge/heim@files.example",
                "CORP\\nora@files.example",
            ),
            // Without an `@` behind it a port is a port, and without a port
            // there is nothing to doubt.
            (
                "https://portal.example:8443/team",
                "https://portal.example:8443/team",
            ),
            ("https://[::1]/@team", "https://[::1]/@team"),
            (
                "https://portal.example/a:b@team",
                "https://portal.example/a:b@team",
            ),
        ] {
            let card = FieldCard::address("card", address);
            let Field::Address(value) = &card.field else {
                panic!("an address");
            };
            assert_eq!(value.as_ref(), shown);
            assert_eq!(card.field.accessible_value().as_deref(), Some(shown));
        }
    }

    /// What stands in front of an address and shows nothing does not hide a
    /// password from whoever looks for it.
    #[test]
    fn a_space_in_front_of_an_address_changes_nothing() {
        for space in [" ", "\t", "\n", "\u{a0}", "\u{1}", "\u{200b}", " \u{202e} "] {
            for (address, shown) in [
                ("//ida:geheim@host.example", "//ida@host.example"),
                (
                    "https://ida:geheim@host.example/x",
                    "https://ida@host.example/x",
                ),
                ("ida:geheim@host.example", "ida@host.example"),
                ("https://host.example/x", "https://host.example/x"),
            ] {
                let address = format!("{space}{address}");
                assert_eq!(without_password(&address), shown, "{address:?}");
            }
            // Between the slashes it hides the host no better.
            let address = format!("https://{space}/ida:geheim@host.example");
            assert!(
                !without_password(&address).contains("geheim"),
                "{address:?}"
            );

            // Of one that is too long nobody can say what its host is.
            for long in [
                format!("{space}https://ida:a@secret{}", ".x".repeat(10_000)),
                format!("{space}https://host.example/{}", "x".repeat(10_000)),
                format!("{}https://ida:geheim@host.example", space.repeat(10_000)),
            ] {
                assert_eq!(without_password(&long), "\u{2026}");
            }
        }
    }

    proptest! {
        /// No matter what is in front of it, how long it is and what follows.
        #[test]
        fn no_address_shows_its_password(
            unseen in "[ \t\r\n\u{a0}\u{200b}\u{202e}\u{feff}]{0,3}",
            many in prop_oneof![3 => 0..3_usize, 1 => 3_000..10_010_usize],
            scheme in select(vec![
                "", "https://", "http:///", "//", "\\\\", "smb://", "https:// /", "https:\\\\", "http:",
            ]),
            other in select(vec!["", "", "a:Q@", "a:Q@c\\", "a:/Q@"]),
            user in "[a-d.\\\\]{0,8}",
            parts in vec(("[Q-W]{1,3}|[2-9]{1,3}", select(vec![
                "", "/", "@", ":", "?", "#", "%", "\\", "{", "@:", "\u{fe0f}",
            ])), 1..5),
            repeats in prop_oneof![3 => Just(1_usize), 1 => 1_000..2_500_usize],
            path in "(/[x-z@:]{0,6}){0,2}",
            filler in select(vec![0_usize, 12_000]),
        ) {
            let parts = parts.iter().map(|(text, sign)| format!("{text}{sign}"));
            let password = parts.collect::<String>().repeat(repeats);
            let address = format!(
                "{}{unseen}{scheme}{other}{user}:{password}@host.example{path}{}",
                " ".repeat(many),
                "y".repeat(filler),
            );
            let shown = without_password(&address);
            // In `https://nora:ge@heim/x@host.example` a browser goes to
            // `heim`, and another host would be a lie. A part of the password
            // that is no such host has no place on the screen.
            let opens = to_open(&address).and_then(|url| Url::parse(&url).ok());
            let opens = opens.or_else(|| parsed(&address));
            let is_where_it_leads = |name: &str| {
                opens.as_ref().is_some_and(|url| {
                    let alone = Url::parse(&format!("{}://{name}", url.scheme()));
                    url.has_host() && alone.is_ok_and(|alone| alone.host() == url.host())
                })
            };
            let cut = shown.strip_suffix(LEFT_OUT);
            let rest = match cut.and_then(|cut| cut.rsplit_once('@')) {
                Some((login, name)) if is_where_it_leads(name) => login,
                _ => &shown,
            };
            // Nothing else has these letters.
            let is_of_the_password = |c| matches!(c, 'Q'..='W' | '2'..='9');
            prop_assert!(!rest.contains(is_of_the_password), "{} of {}", shown, address);
        }
    }

    /// A card shows where an address leads: the host apart from what follows
    /// it, without the scheme every address has. Assistive technology gets
    /// the address with its scheme.
    #[test]
    fn an_address_shows_its_host_apart() {
        for (address, host, rest) in [
            (
                "https://portal.example/login?a=b",
                "portal.example",
                "/login?a=b",
            ),
            ("HTTPS://portal.example/", "portal.example", ""),
            ("https://portal.example", "portal.example", ""),
            ("https://portal.example#top", "portal.example", "#top"),
            (
                "https://n.weiss@portal.example:8443/x",
                "n.weiss@portal.example:8443",
                "/x",
            ),
            (
                "http://portal.example/login",
                "http://portal.example",
                "/login",
            ),
            (
                "rdp://ts1.nordhafen.example",
                "rdp://ts1.nordhafen.example",
                "",
            ),
            ("portal.example/login", "portal.example", "/login"),
            ("https:///portal.example/login", "/portal.example", "/login"),
            (
                "smb://CORP\\nora@files.example/team",
                "smb://CORP\\nora@files.example",
                "/team",
            ),
            ("https://", "https://", ""),
            (
                "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}",
                "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}",
                "",
            ),
        ] {
            assert_eq!(host_and_rest(address), (host, rest), "{address}");
        }
        let card = FieldCard::address("card", "https://portal.example/login");
        assert_eq!(
            card.field.accessible_value().as_deref(),
            Some("https://portal.example/login")
        );
    }

    /// In a card of the preview's width the host of a long address is drawn
    /// whole and what follows it gives way. Only a host that is wider than
    /// the card itself is shortened, and then in its middle.
    #[gpui::test]
    fn the_host_of_a_long_address_stays_in_view(cx: &mut TestAppContext) {
        let host = |cx: &mut TestAppContext, address: &'static str| {
            let cx = probe::window(cx, move |_, _| {
                div()
                    .w(px(284.))
                    .child(FieldCard::address("card", address).on_copy(|_, _, _| {}))
                    .into_any_element()
            });
            let host = cx.debug_bounds("fp-field-card-host").expect("the host");
            let glyph = cx.debug_bounds("fp-field-card-glyph").expect("the glyph");
            assert!(host.right() <= glyph.left(), "{address}");
            host.size.width
        };
        let alone = host(cx, "https://sap.nordhafen.example");
        let long = host(
            cx,
            "https://sap.nordhafen.example/sap/bc/ui2/flp?sap-client=100&sap-language=DE",
        );
        assert_eq!(long, alone, "the host lost a letter");
    }

    /// The password and the code show dots whatever they are, and the card
    /// of either has no value for assistive technology.
    #[test]
    fn a_secret_shows_as_dots_and_has_no_value() {
        assert_eq!(MASK.chars().count(), 12);
        for field in [
            Field::Password,
            Field::Code {
                remaining: Duration::from_secs(4),
                period: PERIOD,
            },
        ] {
            assert_eq!(field.accessible_value(), None);
        }
        assert!(MASKED_CODE.chars().all(|c| c == '•' || c == ' '));
    }

    /// The first line names the value and the keys the caller gave, and only
    /// those.
    #[test]
    fn the_label_stands_with_the_keys_it_was_given() {
        let labels: Vec<String> = CARDS
            .iter()
            .map(|(_, build)| build().first_line().to_string())
            .collect();
        assert_eq!(
            labels,
            [
                "User name · \u{2318}C",
                "Password · \u{21e7}\u{2318}C",
                "One-time code · \u{2325}\u{2318}C",
                "Address",
            ]
        );
        assert_eq!(
            FieldCard::password("card").shortcut("cmd-u").first_line(),
            "Password · \u{2318}U"
        );
    }

    fn live(
        cx: &mut TestAppContext,
        build: Build,
        copies: Rc<Cell<usize>>,
    ) -> &mut VisualTestContext {
        probe::window(cx, move |_, _| {
            let copies = copies.clone();
            div()
                .w(px(284.))
                .child(build().on_copy(move |_, _, _| copies.set(copies.get() + 1)))
                .into_any_element()
        })
    }

    /// A click anywhere on the card copies: on the label, on the value, on
    /// the glyph and in the corners. So do Return and Space while it has
    /// focus, which Tab brings, with a ring that shows it.
    #[gpui::test]
    fn the_whole_card_copies(cx: &mut TestAppContext) {
        for (card, build) in CARDS {
            let copies = Rc::new(Cell::new(0));
            let cx = live(cx, build, copies.clone());
            let bounds = cx.debug_bounds("fp-field-card").expect("the card");
            let inset = |x: f32, y: f32| bounds.origin + Point::new(px(x), px(y));
            let spots = [
                inset(4., 4.),
                bounds.bottom_right() - Point::new(px(4.), px(4.)),
                cx.debug_bounds("fp-field-card-label")
                    .expect("label")
                    .center(),
                cx.debug_bounds("fp-field-card-value")
                    .expect("value")
                    .center(),
                cx.debug_bounds("fp-field-card-glyph")
                    .expect("glyph")
                    .center(),
            ];
            for (index, spot) in spots.into_iter().enumerate() {
                cx.simulate_click(spot, Modifiers::none());
                assert_eq!(copies.get(), index + 1, "{card}, spot {index}");
            }
            assert!(
                cx.debug_bounds("fp-focus-ring").is_none(),
                "{card}: a click"
            );
            cx.simulate_keystrokes("tab");
            if cx.debug_bounds("fp-focus-ring").is_none() {
                cx.simulate_keystrokes("tab");
            }
            assert!(cx.debug_bounds("fp-focus-ring").is_some(), "{card}: Tab");
            // A key press is a key down and a key up, which makes the click.
            for (key, copied) in [("enter", 6), ("space", 7)] {
                let keystroke =
                    Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key");
                cx.simulate_event(gpui::KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                cx.simulate_event(gpui::KeyUpEvent { keystroke });
                assert_eq!(copies.get(), copied, "{card}: {key} copies");
            }
        }
    }

    /// Every card is equally high, whatever it shows, and a copy moves
    /// nothing: only the color and the glyph change.
    #[gpui::test]
    fn the_cards_are_equally_high_and_a_copy_moves_nothing(cx: &mut TestAppContext) {
        let mut sizes = Vec::new();
        for (_, build) in CARDS {
            for copied in CopyState::ALL {
                let cx = probe::window(cx, move |_, _| {
                    div()
                        .w(px(284.))
                        .child(build().copied(copied).on_copy(|_, _, _| {}))
                        .into_any_element()
                });
                let card = cx.debug_bounds("fp-field-card").expect("the card").size;
                let glyph = cx.debug_bounds("fp-field-card-glyph").expect("the glyph");
                sizes.push((card, glyph));
            }
        }
        let first = sizes[0];
        assert!(sizes.iter().all(|size| *size == first), "{sizes:#?}");
        assert_ne!(LIGHT.flash_copy_bg.hsla, LIGHT.card_bg.hsla);
        assert_ne!(LIGHT.flash_copy_bg.hsla, LIGHT.card_hover_bg.hsla);
    }

    /// While the card has the color of the flash its words are as easy to
    /// read as any other, in both looks and with increased contrast: the label
    /// with its keys, the dots of the password and the seconds of a code.
    /// The value is in `text_primary` anyway.
    #[test]
    fn the_words_of_a_card_that_was_copied_can_be_read() {
        for mode in Mode::ALL {
            let colors = mode.colors();
            let ground = over(colors.flash_copy_bg, colors.card_bg.rgb);
            let least = if mode.increased_contrast() { 7. } else { 4.5 };
            let words = |copied| {
                let card = FieldCard::password("card").copied(copied);
                let mut words = [
                    ("the label", card.label(colors)),
                    ("the dots", dots(div(), copied, colors)),
                    ("time", seconds(Duration::from_secs(12), copied, colors)),
                    (
                        "little time",
                        seconds(Duration::from_secs(2), copied, colors),
                    ),
                ];
                words
                    .each_mut()
                    .map(|(what, part)| (*what, part.style().text.color.expect("a color")))
            };
            for (what, color) in words(CopyState::Flash) {
                let reached = ratio(u32::from(Rgba::from(color)) >> 8, ground);
                assert!(reached >= least, "{what} in {mode:?}: {reached:.2}");
            }
            assert_eq!(words(CopyState::Check), words(CopyState::Idle));
            assert_ne!(words(CopyState::Flash), words(CopyState::Idle));
        }
    }

    /// Without a handler the card shows its value and nothing to press.
    #[gpui::test]
    fn a_card_without_a_handler_is_no_button(cx: &mut TestAppContext) {
        let id = probe::in_frame(cx, |window, cx| {
            probe::element_id(RenderOnce::render(FieldCard::password("card"), window, cx))
        });
        assert_eq!(id, None);
        let cx = probe::window(cx, |_, _| FieldCard::password("card").into_any_element());
        assert!(cx.debug_bounds("fp-field-card-value").is_some());
        assert!(cx.debug_bounds("fp-field-card-glyph").is_none());
    }
}
