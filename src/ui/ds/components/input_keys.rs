//! What the edit keys do in a text field, and what a field of one line makes
//! of a text that is pasted into it.
//!
//! The Kit's input does the editing. Two things about it are decided here, so
//! that they are the same in every field and with every version of the Kit:
//!
//! - Copy, Cut, Undo and Redo end at the field, also when they find nothing to
//!   do there. An input may hand such a key on, and then it means what it means
//!   in the window behind the field: Cmd+Z in an empty field would bring back an
//!   entry that was deleted.
//! - A line break in a pasted text is never dropped in silence, nor one that
//!   ends a copied line turned into a space. What becomes of it depends on what
//!   the field holds ([`OneLine`]).
//! - Pasted text is in the field the way the vault file will have it, without
//!   the characters a file cannot hold ([`as_in_a_file`]). A secret is not
//!   changed by this, because the file can hold every character of it.
//!
//! Every input of the Kit stands in an element with one of the methods of
//! [`InputKeys`]; `every_input_has_its_keys` below finds one that does not.

use std::borrow::Cow;
use std::collections::HashMap;

use gpui::{App, Entity, Global, InteractiveElement, Subscription, WeakEntity, Window};
use gpui_component::input::{Copy, Cut, InputEvent, InputState, Paste, Redo, TextareaState, Undo};
use zeroize::Zeroizing;

use crate::domain::as_in_a_file;

/// What a field of one line holds, and so what it makes of several lines.
/// Breaks at the start and the end are never part of it: a line comes with one
/// out of a file or a mail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OneLine {
    /// Lines, and the cells of a table, are one space apart.
    Words,
    /// The same, but a link that a mail or a terminal has wrapped is one again.
    Link,
    /// It is taken as it is or not at all. Without the break it would be
    /// another secret, and nobody could see that.
    Secret,
    /// The key for one-time codes. Pages show it in groups and over two lines,
    /// and whoever reads it leaves out every space, so its lines are put
    /// together like words. A link is taken like a secret.
    CodeKey,
}

/// Why a text cannot be what somebody wanted to paste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoreThanOne {
    Line,
    /// It has a tab in it.
    Cell,
}

/// For the element right around an input of the Kit.
pub trait InputKeys: InteractiveElement + Sized {
    /// The input is the last to hear of Copy, Cut, Undo and Redo. The Kit
    /// listens for three of them only while somebody can type in it.
    fn edit_keys_end_here(self) -> Self {
        self.on_action(|_: &Copy, _, _| {})
            .on_action(|_: &Cut, _, _| {})
            .on_action(|_: &Undo, _, _| {})
            .on_action(|_: &Redo, _, _| {})
    }

    /// The same around a field of several lines, which also takes pasted text
    /// without what a vault file cannot hold.
    fn keys_of_lines(self, state: &Entity<TextareaState>, holds: OneLine) -> Self {
        let state = state.clone();
        self.edit_keys_end_here()
            .capture_action(move |_: &Paste, window, cx| {
                // A secret is taken as it is. And the Kit can give each of
                // several cursors a line of its own: what the file cannot hold
                // then goes when the entry is saved.
                if holds == OneLine::Secret || state.read(cx).selections().len() > 1 {
                    return;
                }
                // As below.
                cx.stop_propagation();
                let is_editable = state.read(cx).presentation().is_editable();
                let Some(text) = pasted(is_editable, cx) else {
                    return;
                };
                let text = Zeroizing::new(as_in_a_file(&text).into_owned());
                // It must not delete what is selected.
                if text.is_empty() {
                    return;
                }
                state.update(cx, |state, cx| {
                    state.replace(text.as_str(), window, cx);
                    // The Kit brings the end of what it pastes into view, and
                    // `replace` does not.
                    let end = state.cursor_position();
                    state.set_cursor_position(end, window, cx);
                });
            })
    }

    /// The same around a field of one line, which also takes a pasted text as
    /// one line.
    fn keys_of_one_line(self, state: &Entity<InputState>, holds: OneLine) -> Self {
        let state = state.clone();
        self.edit_keys_end_here()
            .capture_action(move |_: &Paste, window, cx| {
                // The Kit does not read the clipboard as well: macOS can ask
                // each time.
                cx.stop_propagation();
                paste(&state, holds, window, cx);
            })
    }
}

impl<T: InteractiveElement> InputKeys for T {}

/// The text on the clipboard, for a field somebody can type in: `replace` would
/// also change one that is only shown.
fn pasted(is_editable: bool, cx: &mut App) -> Option<Zeroizing<String>> {
    let text = is_editable.then(|| cx.read_from_clipboard()?.text())??;
    (!text.is_empty()).then(|| Zeroizing::new(text))
}

fn paste(state: &Entity<InputState>, holds: OneLine, window: &mut Window, cx: &mut App) {
    let is_editable = state.read(cx).presentation().is_editable();
    let Some(text) = pasted(is_editable, cx) else {
        return;
    };
    match holds.takes(&text) {
        Ok(line) if line.is_empty() => {}
        Ok(line) => state.update(cx, |state, cx| state.replace(line.as_str(), window, cx)),
        Err(why) => refuse_paste(state, why, cx),
    }
}

fn ends_a_line(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// A tab stands between two cells of a table. A field of one line shows
/// nothing of it and cannot hold one.
fn ends_a_part(c: char) -> bool {
    ends_a_line(c) || c == '\t'
}

/// Whether an input of one line can have `text` as it is. It shows nothing of
/// a tab or a break, and with the next letter it may write the text back
/// without them.
pub fn fits_one_line(text: &str) -> bool {
    !text.contains(ends_a_part)
}

/// The link whose lines these are, if they are nothing else.
///
/// A name below a link looks much like the rest of it. So the first line has to
/// have the whole host: `https://example.com` with `nora` below it must not
/// lead to `example.comnora`. Behind the host nobody can tell, and there the
/// lines come together.
fn unwrapped(text: &str) -> Option<Zeroizing<String>> {
    // These two are one end and no empty line.
    let text = Zeroizing::new(text.trim().replace("\r\n", "\n"));
    let lines: Vec<_> = text.split(ends_a_line).map(str::trim).collect();
    let is_a_part = |line: &&str| !line.is_empty() && !line.contains(char::is_whitespace);
    let (scheme, rest) = lines.first()?.split_once("://")?;
    // Mails put a link in these brackets.
    let scheme = scheme.strip_prefix('<').unwrap_or(scheme);
    let is_scheme = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    // Browsers skip every slash before the host, and take a backslash for one.
    // It ends no host for certain: `smb://CORP\nora@files.example` has a login.
    let host = rest.trim_start_matches(['/', '\\']);
    let has_the_host = host.find(['/', '?', '#']).is_some_and(|end| end > 0);
    let link = Zeroizing::new(lines.concat());
    let is_one = link.matches("://").count() == 1;
    (is_scheme && has_the_host && is_one && lines.iter().all(is_a_part)).then_some(link)
}

impl OneLine {
    /// What an input of one line shows of `text`. The Kit leaves out every
    /// break and every tab, and "Maria" and "Vogt" would be one word as soon as
    /// somebody types a letter.
    pub fn shows(self, text: &str) -> Zeroizing<String> {
        self.takes(text).unwrap_or_default()
    }

    fn takes(self, text: &str) -> Result<Zeroizing<String>, MoreThanOne> {
        let written = match self {
            Self::Words | Self::Link => as_in_a_file(text),
            // It is taken as it is, or not at all.
            Self::Secret | Self::CodeKey => Cow::Borrowed(text),
        };
        // Somebody can paste a secret into the wrong field.
        let written = match written {
            Cow::Owned(written) => Some(Zeroizing::new(written)),
            Cow::Borrowed(_) => None,
        };
        let text = written.as_ref().map_or(text, |written| written.as_str());
        let line = text.trim_matches(ends_a_part);
        if self == Self::Link
            && let Some(link) = unwrapped(text)
        {
            return Ok(link);
        }
        let joins = match self {
            Self::Words | Self::Link => true,
            Self::Secret => false,
            Self::CodeKey => !line.contains("://"),
        };
        if joins && text.contains(ends_a_part) {
            let parts = text.split(ends_a_part).map(str::trim);
            let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
            Ok(Zeroizing::new(parts.join(" ")))
        } else if !line.contains(ends_a_part) {
            Ok(Zeroizing::new(line.to_owned()))
        } else if line.contains(ends_a_line) {
            Err(MoreThanOne::Line)
        } else {
            Err(MoreThanOne::Cell)
        }
    }
}

/// The fields that did not take what was pasted last, and why. Nothing of the
/// text is in here. A field is in it until it has another value: the
/// subscription hears what is typed, and [`forget_refused_paste`] is for the
/// rest.
#[derive(Default)]
struct RefusedPastes(HashMap<WeakEntity<InputState>, (MoreThanOne, Subscription)>);

impl Global for RefusedPastes {}

/// The line about it is drawn by whoever has the field, which nobody here
/// knows.
fn refuse_paste(state: &Entity<InputState>, why: MoreThanOne, cx: &mut App) {
    let until = cx.subscribe(state, |state, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            forget_refused_paste(&state, cx);
        }
    });
    let fields = &mut cx.default_global::<RefusedPastes>().0;
    fields.insert(state.downgrade(), (why, until));
    // Nothing else has changed that anybody would draw again for.
    cx.refresh_windows();
}

/// Why the field did not take the last paste, until it has another value.
pub fn refused_paste(state: &Entity<InputState>, cx: &App) -> Option<MoreThanOne> {
    let fields = &cx.try_global::<RefusedPastes>()?.0;
    fields.get(&state.downgrade()).map(|(why, _)| *why)
}

/// The app has put something else into the field, or in the place of the
/// secret it stands for. The input tells only what somebody types. Whoever
/// calls this draws the page again.
pub fn forget_refused_paste(state: &Entity<InputState>, cx: &mut App) {
    if refused_paste(state, cx).is_some() {
        let fields = &mut cx.global_mut::<RefusedPastes>().0;
        fields.remove(&state.downgrade());
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui::{
        AppContext as _, ClipboardItem, Context, FocusHandle, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, VisualTestContext, div, px,
    };
    use gpui_component::Root;
    use gpui_component::input::{Input, Textarea};

    use super::super::probe;
    use super::*;

    #[test]
    fn a_line_break_keeps_the_words_apart() {
        for (copied, stands) in [
            ("one line", "one line"),
            (" spaces  stay ", " spaces  stay "),
            ("ends\n", "ends"),
            ("ends\r\n", "ends"),
            ("\r\n\tends \t\r\n", "ends"),
            ("two\nlines", "two lines"),
            ("two\r\nlines", "two lines"),
            ("two \n\n  lines", "two lines"),
            ("Host\tClient\t\tUser\n", "Host Client User"),
            ("a\u{2028}b\u{2029}c\u{85}d\u{b}e\u{c}", "a b c d e"),
            ("\n \t\r\n", ""),
            ("\0a\u{1}\u{1b}b\u{fffe}\u{1f}", "ab"),
        ] {
            let line = OneLine::Words.takes(copied).expect("words are taken");
            assert_eq!(*line, stands, "{copied:?}");
        }
    }

    #[test]
    fn a_wrapped_link_is_one_again() {
        for (copied, stands) in [
            ("https://a.example/b", "https://a.example/b"),
            ("https://a.example/b\r\n", "https://a.example/b"),
            ("https://a.example/lo\ngin\n", "https://a.example/login"),
            ("https://a.example/lo\r\ngi\r\nn", "https://a.example/login"),
            // The rest is often set in a little.
            ("  https://a.example/lo \n\t gin", "https://a.example/login"),
            ("https://a.example?go=\nhome", "https://a.example?go=home"),
            ("https://a.example#\nhome", "https://a.example#home"),
            ("ssh+git://a.example/re\npo", "ssh+git://a.example/repo"),
            ("<https://a.example/lo\ngin>", "<https://a.example/login>"),
            ("https:///a.example/lo\ngin", "https:///a.example/login"),
            // Mail and Notes have a line end of their own.
            ("https://a.example/lo\u{2028}gin", "https://a.example/login"),
            ("https://a.example/lo\rgin", "https://a.example/login"),
            ("https://a.example/lo\ngin\n ", "https://a.example/login"),
            ("https://a.example/lo\ngin\n \n", "https://a.example/login"),
            (" \nhttps://a.example/lo\ngin", "https://a.example/login"),
            // Nobody can tell this name from the rest of a link.
            (
                "https://a.example/login\nnora",
                "https://a.example/loginnora",
            ),
            // Another host is worse than a link that is broken in sight.
            ("https://a.example\nnora", "https://a.example nora"),
            ("https://a.exam\nple/login", "https://a.exam ple/login"),
            ("https:\n//a.example/b", "https: //a.example/b"),
            // A slash before the host does not end it.
            ("https:///a.example\nnora", "https:///a.example nora"),
            (
                "https:///a.example\nnora@c.example",
                "https:///a.example nora@c.example",
            ),
            ("https:///\na.example", "https:/// a.example"),
            ("https://\\/a.example\nnora", "https://\\/a.example nora"),
            ("https:///?go=\nnora", "https:///?go= nora"),
            (
                "https://a.example\\\nnora@c.example/d",
                "https://a.example\\ nora@c.example/d",
            ),
            // Nothing that is wrapped has these.
            ("https://a.example/b\tnora", "https://a.example/b nora"),
            ("https://a.example/b\n\nnora", "https://a.example/b nora"),
            (
                "https://a.example/b\u{2028}\nnora",
                "https://a.example/b nora",
            ),
            ("https://a.example/b\r\r\nnora", "https://a.example/b nora"),
            (
                "https://a.example/b\nNora Weiss",
                "https://a.example/b Nora Weiss",
            ),
            (
                "https://a.example/b\nhttps://c.example/d",
                "https://a.example/b https://c.example/d",
            ),
            (
                "https://a.example/b\nhttps:\n//c.example/d",
                "https://a.example/b https: //c.example/d",
            ),
            // No link, or something in front of it.
            ("a.example/lo\ngin", "a.example/lo gin"),
            ("Bank\nhttps://a.example/b", "Bank https://a.example/b"),
            (
                "Bank:https://a.example/lo\ngin",
                "Bank:https://a.example/lo gin",
            ),
            ("\n \n", ""),
        ] {
            let link = OneLine::Link.takes(copied).expect("a link is taken");
            assert_eq!(*link, stands, "{copied:?}");
        }
    }

    #[test]
    fn a_secret_is_never_changed_inside() {
        use MoreThanOne::{Cell, Line};
        for (copied, stands) in [
            ("secret", Ok("secret")),
            ("secret\n", Ok("secret")),
            ("\r\nsecret\r\n", Ok("secret")),
            ("\tsecret\t\n", Ok("secret")),
            (" two  words \n", Ok(" two  words ")),
            ("\n\t\n", Ok("")),
            ("sec\nret", Err(Line)),
            ("sec\r\nret\r\n", Err(Line)),
            ("sec\u{2028}ret", Err(Line)),
            ("sec\tret", Err(Cell)),
            ("sec\tr\net", Err(Line)),
        ] {
            let line = OneLine::Secret.takes(copied);
            let line = line.as_deref().map(String::as_str);
            assert_eq!(line, stands.as_ref().copied(), "{copied:?}");
        }
    }

    /// What the key is read as without its spaces, and a link is no key.
    #[test]
    fn a_key_for_codes_is_put_together_and_a_link_is_not() {
        use MoreThanOne::{Cell, Line};
        for (copied, stands) in [
            ("JBSW Y3DP\r\nEHPK 3PXP\r\n", Ok("JBSW Y3DP EHPK 3PXP")),
            ("JBSW\tY3DP", Ok("JBSW Y3DP")),
            (
                "otpauth://totp/a?secret=JBSW\n",
                Ok("otpauth://totp/a?secret=JBSW"),
            ),
            ("otpauth://totp/a?secret=JBSW\nY3DP", Err(Line)),
            ("otpauth://totp/a?\tsecret=JBSW", Err(Cell)),
        ] {
            let line = OneLine::CodeKey.takes(copied);
            let line = line.as_deref().map(String::as_str);
            assert_eq!(line, stands.as_ref().copied(), "{copied:?}");
        }
    }

    const EDITS: [&str; 4] = ["cmd-c", "cmd-x", "cmd-z", "cmd-shift-z"];

    /// Two fields, and around them a window that notes which of the edit keys
    /// it hears of.
    struct Around {
        focus: FocusHandle,
        line: Entity<InputState>,
        lines: Entity<TextareaState>,
        heard: Vec<&'static str>,
        reads_only: bool,
        holds: OneLine,
        /// How often it was drawn.
        drawn: usize,
    }

    impl Render for Around {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.drawn += 1;
            let line = Input::new(&self.line).readonly(self.reads_only);
            let lines = Textarea::new(&self.lines).readonly(self.reads_only);
            div()
                .track_focus(&self.focus)
                .w(px(200.))
                .on_action(cx.listener(|this, _: &Copy, _, _| this.heard.push("cmd-c")))
                .on_action(cx.listener(|this, _: &Cut, _, _| this.heard.push("cmd-x")))
                .on_action(cx.listener(|this, _: &Undo, _, _| this.heard.push("cmd-z")))
                .on_action(cx.listener(|this, _: &Redo, _, _| this.heard.push("cmd-shift-z")))
                .child(div().keys_of_one_line(&self.line, self.holds).child(line))
                .child(div().keys_of_lines(&self.lines, self.holds).child(lines))
        }
    }

    /// A window with `text` in both fields, and the clipboard of a test.
    fn window<'a>(
        cx: &'a mut TestAppContext,
        text: &str,
    ) -> (Entity<Around>, &'a mut VisualTestContext) {
        cx.update(gpui_component::init);
        let mut around = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let line = cx.new(|cx| InputState::new(window, cx));
            let lines = cx.new(|cx| TextareaState::new(window, cx));
            line.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
            lines.update(cx, |state, cx| state.set_value(text.to_owned(), window, cx));
            let view = cx.new(|cx| Around {
                focus: cx.focus_handle(),
                line,
                lines,
                heard: Vec::new(),
                reads_only: false,
                holds: OneLine::Words,
                drawn: 0,
            });
            around = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.write_to_clipboard(ClipboardItem::new_string("from elsewhere".into()));
        (around.expect("the window"), cx)
    }

    /// The same with the cursor in the field of one line.
    fn in_the_line<'a>(
        cx: &'a mut TestAppContext,
        text: &str,
    ) -> (
        Entity<Around>,
        Entity<InputState>,
        &'a mut VisualTestContext,
    ) {
        let (around, cx) = window(cx, text);
        let line = around.read_with(cx, |around, _| around.line.clone());
        cx.update(|window, cx| line.update(cx, |line, cx| line.focus(window, cx)));
        cx.run_until_parked();
        (around, line, cx)
    }

    fn paste(text: &str, cx: &mut VisualTestContext) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
        cx.simulate_keystrokes("cmd-v");
    }

    fn value(line: &Entity<InputState>, cx: &VisualTestContext) -> String {
        line.read_with(cx, |line, _| line.value().to_string())
    }

    /// Kit 1.0 hands on Copy, Undo and Redo when it finds nothing to do, and
    /// every version Cut, Undo and Redo while the field is only there to read.
    #[gpui::test]
    fn an_edit_key_with_nothing_to_do_ends_at_the_field(cx: &mut TestAppContext) {
        for (text, reads_only) in [("", false), ("typed", false), ("typed", true)] {
            let (around, cx) = window(cx, text);
            around.update(cx, |around, _| around.reads_only = reads_only);
            for in_line in [true, false] {
                cx.update(|window, cx| {
                    let (line, lines) = {
                        let around = around.read(cx);
                        (around.line.clone(), around.lines.clone())
                    };
                    if in_line {
                        line.update(cx, |line, cx| line.focus(window, cx));
                    } else {
                        lines.update(cx, |lines, cx| lines.focus(window, cx));
                    }
                });
                cx.run_until_parked();
                for key in EDITS {
                    cx.simulate_keystrokes(key);
                }
            }
            let heard = around.read_with(cx, |around, _| around.heard.clone());
            assert_eq!(heard, [""; 0], "with {text:?}, to read: {reads_only}");
            let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
            assert_eq!(clipboard.as_deref(), Some("from elsewhere"));
        }
    }

    /// The window of these tests hears each of them when no field does.
    #[gpui::test]
    fn the_window_hears_the_keys_that_no_field_has(cx: &mut TestAppContext) {
        let (around, cx) = window(cx, "");
        let focus = around.read_with(cx, |around, _| around.focus.clone());
        cx.update(|window, cx| window.focus(&focus, cx));
        cx.run_until_parked();
        cx.dispatch_action(Copy);
        cx.dispatch_action(Cut);
        cx.dispatch_action(Undo);
        cx.dispatch_action(Redo);
        let heard = around.read_with(cx, |around, _| around.heard.clone());
        assert_eq!(heard, EDITS);
    }

    #[gpui::test]
    fn a_pasted_text_takes_the_place_of_what_is_selected(cx: &mut TestAppContext) {
        let (_, line, cx) = in_the_line(cx, "before");
        cx.simulate_keystrokes("cmd-a");
        paste("two\r\nlines\r\n", cx);
        assert_eq!(value(&line, cx), "two lines");
        paste("\tand a cell", cx);
        assert_eq!(value(&line, cx), "two linesand a cell");
        // Each paste is one step.
        cx.simulate_keystrokes("cmd-z");
        assert_eq!(value(&line, cx), "two lines");
        cx.simulate_keystrokes("cmd-z");
        assert_eq!(value(&line, cx), "before");
        // The Edit menu and the menu of the field send the same action.
        cx.simulate_keystrokes("cmd-a");
        cx.dispatch_action(Paste);
        assert_eq!(value(&line, cx), "and a cell");
    }

    #[gpui::test]
    fn an_empty_paste_deletes_nothing(cx: &mut TestAppContext) {
        let (_, line, cx) = in_the_line(cx, "before");
        cx.simulate_keystrokes("cmd-a");
        paste("\r\n\t\n", cx);
        assert_eq!(value(&line, cx), "before");
    }

    /// Nothing in the field changes, so nothing else would bring the line that
    /// says why. The Edit menu presses no key.
    #[gpui::test]
    fn the_page_is_drawn_again_for_a_paste_that_is_not_taken(cx: &mut TestAppContext) {
        let (around, line, cx) = in_the_line(cx, "before");
        around.update(cx, |around, cx| {
            around.holds = OneLine::Secret;
            cx.notify();
        });
        cx.write_to_clipboard(ClipboardItem::new_string("two\nlines".into()));
        cx.run_until_parked();
        let drawn = around.read_with(cx, |around, _| around.drawn);
        cx.dispatch_action(Paste);
        cx.run_until_parked();
        assert!(around.read_with(cx, |around, _| around.drawn) > drawn);
        let why = cx.update(|_, cx| refused_paste(&line, cx));
        assert_eq!(why, Some(MoreThanOne::Line));
        assert_eq!(value(&line, cx), "before");
    }

    /// `replace` writes into any field, unlike the paste of the Kit.
    #[gpui::test]
    fn a_field_that_cannot_be_typed_into_takes_no_paste(cx: &mut TestAppContext) {
        let (around, line, cx) = in_the_line(cx, "before");
        for (reads_only, stands) in [(true, "before"), (false, "before after")] {
            around.update(cx, |around, cx| {
                around.reads_only = reads_only;
                cx.notify();
            });
            cx.run_until_parked();
            paste(" after", cx);
            assert_eq!(value(&line, cx), stands);
        }
    }

    /// As when somebody types: what they go on with can be seen.
    #[gpui::test]
    fn the_end_of_a_long_paste_is_in_view(cx: &mut TestAppContext) {
        let (_, line, cx) = in_the_line(cx, "");
        paste(&"0123456789 ".repeat(20), cx);
        let long = value(&line, cx).len();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let caret = line.read_with(cx, |line, _| line.range_to_bounds(&(long - 1..long)));
        let caret = caret.expect("the last letter").right();
        assert!(caret > px(100.) && caret <= px(200.), "{caret:?}");
    }

    /// The same in a field of several lines, and nothing else is different from
    /// a paste of the Kit.
    #[gpui::test]
    fn several_lines_come_as_the_vault_file_has_them(cx: &mut TestAppContext) {
        let (around, cx) = window(cx, "ab");
        let lines = around.read_with(cx, |around, _| around.lines.clone());
        let text = |cx: &VisualTestContext| lines.read_with(cx, |it, _| it.value().to_string());
        cx.update(|window, cx| {
            lines.update(cx, |lines, cx| {
                lines.focus(window, cx);
                lines.set_selections(vec![(1..1, false)], cx);
            });
        });
        paste("one\u{b}two\r\n\tthree\u{1}\n", cx);
        assert_eq!(text(cx), "aone\ntwo\n\tthree\nb");
        cx.simulate_keystrokes("cmd-z");
        assert_eq!(text(cx), "ab", "one step");

        cx.update(|_, cx| {
            lines.update(cx, |lines, cx| {
                lines.set_selections(vec![(0..2, true)], cx);
            });
        });
        paste("\u{1}", cx);
        assert_eq!(text(cx), "ab", "nothing is deleted");
        paste("new\u{1}", cx);
        assert_eq!(text(cx), "new", "it takes the place of what is selected");

        cx.update(|window, cx| {
            lines.update(cx, |lines, cx| {
                lines.set_value("a\nb", window, cx);
                lines.set_selections(vec![(1..1, false), (3..3, false)], cx);
            });
        });
        paste("1\n2", cx);
        assert_eq!(text(cx), "a1\nb2", "a line for each cursor");
    }

    #[gpui::test]
    fn a_secret_keeps_every_character(cx: &mut TestAppContext) {
        let (around, line, cx) = in_the_line(cx, "");
        let lines = around.update(cx, |around, _| {
            around.holds = OneLine::Secret;
            around.lines.clone()
        });
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        paste("a\u{1}b", cx);
        assert_eq!(value(&line, cx), "a\u{1}b");

        cx.update(|window, cx| lines.update(cx, |lines, cx| lines.focus(window, cx)));
        paste("a\u{1}b\nc", cx);
        let several = lines.read_with(cx, |lines, _| lines.value().to_string());
        assert_eq!(several, "a\u{1}b\nc");
    }

    /// An input without its keys would work until the Kit changes its mind.
    #[test]
    fn every_input_has_its_keys() {
        let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
        let mut files = Vec::new();
        probe::rust_files(&ui, &mut files);
        files.retain(|file| !file.ends_with("tests.rs"));
        let calls = |code: &str, name: &str| {
            let part_of_a_name = |c: char| c.is_alphanumeric() || c == '_';
            let found = code.match_indices(name);
            found
                .filter(|(at, _)| !code[..*at].ends_with(part_of_a_name))
                .count()
        };
        let mut inputs = 0;
        for file in files {
            let source = std::fs::read_to_string(&file).expect("read source");
            let code = probe::code_only(&source);
            let here = calls(&code, "Input::new(") + calls(&code, "Textarea::new(");
            if here > 0 {
                let keys = code.matches(".keys_of_one_line(").count()
                    + code.matches(".keys_of_lines(").count()
                    + code.matches(".edit_keys_end_here()").count();
                assert!(
                    keys >= here,
                    "an input without its keys: {}",
                    file.display()
                );
                let areas = calls(&code, "Textarea::new(");
                assert!(
                    code.matches(".keys_of_lines(").count() >= areas,
                    "a field of several lines without its keys: {}",
                    file.display()
                );
                inputs += here;
            }
        }
        assert!(inputs > 8, "the scan found only {inputs} inputs");
    }
}
