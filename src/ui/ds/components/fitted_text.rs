//! One line of text that gets shorter where it says least.
//!
//! GPUI cuts a line that is too long at its start, at its end or in its
//! middle, whatever stands there. In "petra.engel@nordhafen.example" the
//! person stands at the start, and at the end of "Sign in to NHP 100
//! Nordhafen as N.WEISS" stands the user. A [`FittedText`] is told which
//! parts give way, and in which order, each down to its first character. What
//! is left when none of them can get any shorter is cut in its middle.
//!
//! It asks its box for the width of the whole text and says that it can do
//! with the width it has once every part has given way, so a box around it
//! that shrinks to its content never cuts the rest. Of an address the box
//! leaves the person: the part before the `@` gets shorter only where there is
//! no more room at all.
//!
//! The text is drawn with the style of the element around it. It has no id
//! and no role, so GPUI writes no node for it: the row, the card or the bar
//! it stands in says the whole text.

use std::ops::Range;

use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, ShapedLine, SharedString, Size, Style, TextAlign, TextStyle, Window, px, size,
};
use nucleo_matcher::chars::graphemes;

/// What stands for the characters that are left out.
const LEFT_OUT: char = '\u{2026}';

/// How much wider than its box a text may be and still count as fitting. The
/// layout rounds a box to whole device pixels.
const ROUNDING: Pixels = px(0.5);

/// Where a part that gives way loses its characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    /// Its end goes: "petra.eng…".
    End,
    /// Its middle goes, and its start and its end both show.
    Middle,
}

/// A part of a text that gets shorter before the rest does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GivesWay {
    range: Range<usize>,
    cut: Cut,
    /// How many of its characters a box that shrinks to its content leaves.
    keeps: usize,
}

impl GivesWay {
    /// The name `range` holds, which loses its middle: what tells one from
    /// another often stands at its end.
    pub fn name(range: Range<usize>) -> Self {
        Self {
            range,
            cut: Cut::Middle,
            keeps: 1,
        }
    }

    /// For `user`, which stands at `start` of the text: when it is an
    /// address, its end, as in the main window. Who it is stands before the
    /// `@`, and that stays for as long as it can. `None` for any other user
    /// name.
    pub fn user(user: &str, start: usize) -> Option<Self> {
        let at = user.rfind('@')?;
        let is_address = at > 0 && at + 1 < user.len() && !user.contains(char::is_whitespace);
        is_address.then(|| Self {
            range: start..start + user.len(),
            cut: Cut::End,
            keeps: signs(&user[..at]).len(),
        })
    }

    fn is_inside(&self, other: &Self) -> bool {
        other.range.start <= self.range.start && self.range.end <= other.range.end
    }
}

/// One line of text, shortened where it is told to. No `Debug`: the text is
/// an entry's.
pub struct FittedText {
    text: SharedString,
    gives: Vec<GivesWay>,
}

impl FittedText {
    /// `text` on one line, `gives` in the order in which they give way. A
    /// part may lie inside a later one, which then gives way as a whole. A
    /// part that is not in the text is left out.
    pub fn new(text: impl Into<SharedString>, gives: impl IntoIterator<Item = GivesWay>) -> Self {
        let text = text.into();
        // GPUI shapes a line without breaks. Each is one byte, as the space
        // is, so the parts stay where they are.
        let text = if text.contains(['\n', '\r']) {
            text.replace(['\n', '\r'], " ").into()
        } else {
            text
        };
        let gives = gives
            .into_iter()
            .filter(|part| text.get(part.range.clone()).is_some())
            .collect();
        Self { text, gives }
    }
}

#[cfg(test)]
impl FittedText {
    pub(super) fn text(&self) -> &SharedString {
        &self.text
    }

    pub(super) fn gives(&self) -> &[GivesWay] {
        &self.gives
    }
}

/// `text` in the characters somebody sees. A letter and an accent of its own
/// are one, as in the names of files on a Mac, and so is an emoji that is made
/// of several. Nothing is cut between them.
fn signs(text: &str) -> Vec<&str> {
    // Nothing below this joins the character before it.
    const FIRST_ACCENT: char = '\u{300}';
    let mut chars = text.char_indices().map(|(at, c)| (at, at + c.len_utf8()));
    if text.chars().all(|c| c < FIRST_ACCENT) {
        return chars.map(|(at, end)| &text[at..end]).collect();
    }
    let mut signs = Vec::new();
    let mut from = 0;
    chars.next();
    for (at, end) in chars {
        // `graphemes` has only the first `char` of each, so where the next one
        // begins shows in how many there are up to here.
        if graphemes(&text[from..end]).nth(1).is_some() {
            signs.push(&text[from..at]);
            from = at;
        }
    }
    signs.push(&text[from..]);
    signs
}

/// `part` with `kept` of its characters and the sign for the rest. A cut end
/// takes a full stop or a hyphen in front of it along.
fn shortened(part: &str, kept: usize, cut: Cut) -> String {
    let signs = signs(part);
    match cut {
        Cut::End => {
            let head = &signs[..kept.min(signs.len())];
            let ends_a_word = |sign: &&str| sign.starts_with(char::is_alphanumeric);
            let word = head
                .iter()
                .rposition(ends_a_word)
                .map(|last| &head[..=last]);
            format!("{}{LEFT_OUT}", word.unwrap_or(head).concat())
        }
        Cut::Middle => {
            let head = signs[..kept.div_ceil(2)].concat();
            let tail = signs[signs.len() - kept / 2..].concat();
            format!("{}{LEFT_OUT}{}", head.trim_end(), tail.trim_start())
        }
    }
}

/// The longest `made(kept)` for `kept` from 1 to `most` characters that
/// `fits`, or `None` when even one is too long.
fn longest(
    most: usize,
    made: impl Fn(usize) -> String,
    fits: &mut impl FnMut(&str) -> bool,
) -> Option<String> {
    let (mut low, mut high) = (0, most);
    let mut best = None;
    while low < high {
        let kept = (low + high).div_ceil(2);
        let text = made(kept);
        if fits(&text) {
            best = Some(text);
            low = kept;
        } else {
            high = kept - 1;
        }
    }
    best
}

/// `text` as long as it `fits`: the parts in `gives` get shorter first, one
/// after the other, then the whole loses its middle.
fn fitted(text: &str, gives: &[GivesWay], mut fits: impl FnMut(&str) -> bool) -> String {
    if fits(text) {
        return text.to_string();
    }
    // The parts that are down to one character each, by where they begin.
    let mut spent: Vec<&GivesWay> = Vec::new();
    for part in gives {
        let chars = signs(&text[part.range.clone()]).len();
        // Without one of two characters there is nothing to gain.
        if chars > 2 {
            spent.retain(|earlier| !earlier.is_inside(part));
            let made = |kept| {
                let parts = spent.iter().map(|part| (*part, 1));
                with_shortened(text, parts.chain([(part, kept)]))
            };
            if let Some(found) = longest(chars - 2, made, &mut fits) {
                return found;
            }
            spent.push(part);
        }
    }
    let count = signs(text).len();
    longest(
        count.saturating_sub(1),
        |kept| shortened(text, kept, Cut::Middle),
        &mut fits,
    )
    .unwrap_or_else(|| LEFT_OUT.to_string())
}

/// `text` with each of `parts` down to as many characters as stand next to it.
fn with_shortened<'a>(
    text: &str,
    parts: impl IntoIterator<Item = (&'a GivesWay, usize)>,
) -> String {
    let mut parts: Vec<(&GivesWay, usize)> = parts.into_iter().collect();
    parts.sort_by_key(|(part, _)| part.range.start);
    let mut shown = String::new();
    let mut from = 0;
    for (part, kept) in parts {
        shown.push_str(&text[from..part.range.start]);
        shown.push_str(&shortened(&text[part.range.clone()], kept, part.cut));
        from = part.range.end;
    }
    shown.push_str(&text[from..]);
    shown
}

/// The text with every part down to what it keeps: what it cannot do without.
fn smallest(text: &str, gives: &[GivesWay]) -> String {
    let mut spent: Vec<&GivesWay> = Vec::new();
    for part in gives {
        if signs(&text[part.range.clone()]).len() > 2 {
            spent.retain(|earlier| !earlier.is_inside(part));
            spent.push(part);
        }
    }
    with_shortened(text, spent.iter().map(|part| (*part, part.keeps)))
}

/// `text` as a line in `style`.
fn line(text: SharedString, style: &TextStyle, window: &Window) -> ShapedLine {
    let font_size = style.font_size.to_pixels(window.rem_size());
    let runs = [style.to_run(text.len())];
    window
        .text_system()
        .shape_line(text, font_size, &runs, None)
}

fn line_height(style: &TextStyle, window: &Window) -> Pixels {
    let font_size = style.font_size.to_pixels(window.rem_size());
    window.pixel_snap(
        style
            .line_height
            .to_pixels(font_size.into(), window.rem_size()),
    )
}

impl Element for FittedText {
    type RequestLayoutState = TextStyle;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, TextStyle) {
        let style = window.text_style();
        let height = line_height(&style, window);
        let (text, gives) = (self.text.clone(), self.gives.clone());
        let measured = style.clone();
        let layout = window.request_measured_layout(Style::default(), {
            move |known: Size<Option<Pixels>>, available: Size<AvailableSpace>, window, _| {
                let whole = || line(text.clone(), &measured, window).width().ceil();
                let width = known.width.unwrap_or_else(|| match available.width {
                    AvailableSpace::Definite(room) => whole().min(room),
                    AvailableSpace::MaxContent => whole(),
                    AvailableSpace::MinContent if gives.is_empty() => whole(),
                    AvailableSpace::MinContent => {
                        let least = smallest(&text, &gives);
                        line(least.into(), &measured, window).width().ceil()
                    }
                });
                size(width, height)
            }
        });
        (layout, style)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut TextStyle,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        style: &mut TextStyle,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let room = bounds.size.width + ROUNDING;
        let shown = fitted(&self.text, &self.gives, |text| {
            line(text.to_string().into(), style, window).width() <= room
        });
        #[cfg(test)]
        tests::note_drawn(&shown);
        let height = line_height(style, window);
        // Only a glyph that does not load fails here, as in any text.
        let _ = line(shown.into(), style, window).paint(
            bounds.origin,
            height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;

    use gpui::{
        InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _, TestAppContext,
        div,
    };

    use super::super::probe;
    use super::*;

    thread_local! {
        static DRAWN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn note_drawn(text: &str) {
        DRAWN.with_borrow_mut(|drawn| drawn.push(text.to_string()));
    }

    /// The texts drawn since the last call, as they were drawn.
    pub(crate) fn drawn_texts() -> Vec<String> {
        DRAWN.take()
    }

    const ADDRESS: &str = "petra.engel@nordhafen-logistik.example.com";

    /// `text` in a line of `room` characters.
    fn in_room(text: &str, gives: &[GivesWay], room: usize) -> String {
        fitted(text, gives, |shown| shown.chars().count() <= room)
    }

    /// An address loses its end and keeps the person in front of the `@` whole
    /// for as long as that fits. Nothing is cut out of its middle.
    #[test]
    fn an_address_keeps_the_person() {
        let gives: Vec<GivesWay> = GivesWay::user(ADDRESS, 0).into_iter().collect();
        for (room, shown) in [
            (42, ADDRESS),
            (41, "petra.engel@nordhafen-logistik.example.c…"),
            (30, "petra.engel@nordhafen-logisti…"),
            (14, "petra.engel@n…"),
            (12, "petra.engel…"),
            // There is no room for the person any more.
            (10, "petra.eng…"),
            (7, "petra…"),
            (2, "p…"),
        ] {
            assert_eq!(in_room(ADDRESS, &gives, room), shown, "{room}");
        }
        // In a line, the address gives way and what stands before it stays.
        let text = format!("Client 100 · {ADDRESS}");
        let gives: Vec<GivesWay> = GivesWay::user(ADDRESS, text.len() - ADDRESS.len())
            .into_iter()
            .collect();
        assert_eq!(
            in_room(&text, &gives, 40),
            "Client 100 · petra.engel@nordhafen-logi…"
        );
    }

    /// Only a name with something on both sides of an `@` is an address.
    #[test]
    fn a_name_that_is_no_address_is_cut_in_its_middle() {
        for name in ["N.WEISS", "@nordhafen", "nora@", "nora @ home", ""] {
            assert_eq!(GivesWay::user(name, 0), None, "{name}");
        }
        assert_eq!(in_room("ADMINISTRATOR_01", &[], 9), "ADMI…R_01");
        assert_eq!(in_room("ADMINISTRATOR_01", &[], 0), "…");
    }

    /// A letter stays with an accent of its own, and an emoji that is made of
    /// several stays whole, wherever the room ends and wherever the cut is.
    #[test]
    fn nothing_is_cut_inside_a_character() {
        const FAMILY: &str = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        const FLAGS: [&str; 2] = ["\u{1f1e9}\u{1f1ea}", "\u{1f1eb}\u{1f1f7}"];
        let name = format!(
            "Zoe\u{308}{FAMILY}{FAMILY}So\u{308}hne{}{}",
            FLAGS[0], FLAGS[1]
        );
        let seen = [
            "Z", "o", "e\u{308}", FAMILY, FAMILY, "S", "o\u{308}", "h", "n", "e", FLAGS[0],
            FLAGS[1],
        ];
        assert_eq!(signs(&name), seen);
        assert_eq!(signs("Nora"), ["N", "o", "r", "a"]);
        assert_eq!(signs(""), [""; 0]);

        let begins = |head: &str| (0..=seen.len()).any(|at| seen[..at].concat() == head);
        let ends = |tail: &str| (0..=seen.len()).any(|at| seen[at..].concat() == tail);
        let whole = name.chars().count();
        for room in 1..whole {
            for gives in [vec![], vec![GivesWay::name(0..name.len())]] {
                let shown = in_room(&name, &gives, room);
                let (head, tail) = shown.split_once(LEFT_OUT).expect("a cut");
                assert!(begins(head) && ends(tail), "{room}: {shown}");
            }
        }

        // The end of an address, with the person cut as well.
        let address = "zoe\u{308}.so\u{308}hne\u{308}@nordhafen.example";
        let gives: Vec<GivesWay> = GivesWay::user(address, 0).into_iter().collect();
        assert_eq!(smallest(address, &gives), "zoe\u{308}.so\u{308}hne\u{308}…");
        for (room, shown) in [(8, "zoe\u{308}.s…"), (6, "zoe\u{308}…"), (4, "zo…")] {
            assert_eq!(in_room(address, &gives, room), shown, "{room}");
        }
    }

    /// The parts give way one after the other. What stands between them, the
    /// client and the user, stays.
    #[test]
    fn the_parts_give_way_in_their_order() {
        let title = "NHP 100 Nordhafen Produktion Europa";
        let text = format!("Sign in to {title} as {ADDRESS}");
        let user = text.len() - ADDRESS.len();
        let gives = [
            Some(GivesWay::name(11..11 + title.len())),
            GivesWay::user(ADDRESS, user),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        let whole = text.chars().count();
        assert_eq!(
            in_room(&text, &gives, whole - 10),
            format!("Sign in to NHP 100 Nord…ktion Europa as {ADDRESS}")
        );
        assert_eq!(
            in_room(&text, &gives, whole - 40),
            "Sign in to N… as petra.engel@nordhafen-logistik.exa…"
        );
        assert_eq!(smallest(&text, &gives), "Sign in to N… as petra.engel…");
    }

    /// A part inside a later one goes first. When that is not enough, the
    /// later one gives way as a whole, and what is around it stays.
    #[test]
    fn a_part_inside_another_gives_way_first() {
        let text = format!("NHP 100 as {ADDRESS}");
        let user = text.len() - ADDRESS.len();
        let mut gives: Vec<_> = GivesWay::user(ADDRESS, user).into_iter().collect();
        gives.push(GivesWay::name(user..text.len()));
        let whole = text.chars().count();
        assert_eq!(
            in_room(&text, &gives, whole - 5),
            "NHP 100 as petra.engel@nordhafen-logistik.examp…"
        );
        assert_eq!(in_room(&text, &gives, 26), "NHP 100 as petra.engel@no…");
        assert_eq!(in_room(&text, &gives, 18), "NHP 100 as petra…");
        assert_eq!(smallest(&text, &gives), "NHP 100 as p…");
    }

    /// The box may shrink down to what the parts leave and no further, and
    /// what is drawn in it fits.
    #[gpui::test]
    fn the_box_shrinks_to_what_cannot_give_way(cx: &mut TestAppContext) {
        let gives = || GivesWay::user(ADDRESS, 0);
        let mut widths = Vec::new();
        for room in [600., 200., 20.] {
            drawn_texts();
            let cx = probe::window(cx, move |_, _| {
                div()
                    .w(px(room))
                    .flex()
                    .child(
                        div()
                            .debug_selector(|| "fp-fitted".into())
                            .flex()
                            .child(FittedText::new(ADDRESS, gives())),
                    )
                    .into_any_element()
            });
            let bounds = cx.debug_bounds("fp-fitted").expect("the text");
            widths.push(bounds.size.width);
            let drawn = drawn_texts();
            let last = drawn.last().expect("a text");
            assert!(last.starts_with("petra.engel"), "{last}");
        }
        assert!(widths[0] > widths[2], "{widths:?}");
        assert!(widths[2] > px(20.), "the person was cut: {widths:?}");
    }
}
