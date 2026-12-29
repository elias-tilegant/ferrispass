//! The mark of a vault: a dot in the color of a team, a ring for one's own, and
//! two linked rings for one that others get to as well.
//!
//! It stands before the name of a vault, which says in words what the color
//! says, so the mark writes no node. That others get to a vault is not in its
//! name: a part that draws the mark reads out [`VaultMark::says`]. In the list it stands only at entries in
//! another vault than the rest: a dot means an exception, not decoration.
//!
//! [`VaultBadge`](super::super::VaultBadge) is the same mark with the initial
//! of the vault beside it, for places that do not have the name.

use gpui::{
    App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, SharedString,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::ColorSet;
use crate::ui::ds::typography::u;

/// Diameter of the mark, in points.
const SIZE: f32 = 8.;

/// Width of the ring of one's own vault, in pixels.
const RING: f32 = 1.5;

/// How far the second ring of a shared vault stands from the first, in points.
const APART: f32 = 5.;

/// Width of the edge a dot gets on the ground with increased contrast, in
/// pixels.
const EDGE: f32 = 1.;

/// What a mark lies on, which sets the color of a ring and whether a dot
/// needs an edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui::ds::components) enum MarkOn {
    #[default]
    Paper,
    Ground,
    /// The current row of the sidebar.
    GroundSelected,
}

/// Which vault it is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Own,
    Shared,
    Team(Hsla),
    Other,
}

/// The mark of a vault, 8 points wide, and 13 for a shared one.
#[derive(Clone, Copy, Debug, PartialEq, IntoElement)]
pub struct VaultMark {
    kind: Kind,
    on: MarkOn,
}

impl VaultMark {
    /// One's own vault: a ring.
    pub fn own() -> Self {
        Self::of(Kind::Own)
    }

    /// A vault that others get to as well: two linked rings.
    pub fn shared() -> Self {
        Self::of(Kind::Shared)
    }

    /// The mark for a vault of which only this is known.
    pub fn of_vault(is_shared: bool) -> Self {
        if is_shared {
            Self::shared()
        } else {
            Self::own()
        }
    }

    /// The vault of a team, in `color`, one of the team colors of the tokens.
    pub fn team(color: Hsla) -> Self {
        Self::of(Kind::Team(color))
    }

    /// Any other vault: a dashed ring.
    pub fn other() -> Self {
        Self::of(Kind::Other)
    }

    /// What VoiceOver reads for `words`, which stand beside the mark.
    pub(in crate::ui::ds::components) fn says(self, words: &SharedString) -> SharedString {
        match self.kind {
            Kind::Shared => format!("{words}, {}", tr!("main.place.vault_shared")).into(),
            Kind::Own | Kind::Team(_) | Kind::Other => words.clone(),
        }
    }

    fn of(kind: Kind) -> Self {
        Self {
            kind,
            on: MarkOn::Paper,
        }
    }

    /// What the mark lies on. The part it stands in sets it.
    pub(in crate::ui::ds::components) fn on(mut self, on: MarkOn) -> Self {
        self.on = on;
        self
    }

    fn ring(self, colors: &ColorSet) -> Hsla {
        match self.on {
            MarkOn::Paper => colors.text_secondary.hsla,
            MarkOn::Ground => colors.ground_text_secondary.hsla,
            MarkOn::GroundSelected => colors.ground_selected_glyph.hsla,
        }
    }
}

impl RenderOnce for VaultMark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let edge = colors.ground_mark_edge.hsla;
        let mark = div()
            .debug_selector(|| "fp-vault-mark".into())
            .relative()
            .flex_none()
            .size(u(SIZE))
            .rounded_full();
        match self.kind {
            Kind::Own => mark.border(px(RING)).border_color(self.ring(colors)),
            Kind::Shared => {
                let ring = self.ring(colors);
                let ring = move || {
                    div()
                        .absolute()
                        .top_0()
                        .size(u(SIZE))
                        .rounded_full()
                        .border(px(RING))
                        .border_color(ring)
                };
                mark.w(u(SIZE + APART))
                    .rounded_none()
                    .child(ring().left_0())
                    .child(ring().right_0())
            }
            Kind::Other => mark
                .border(px(RING))
                .border_dashed()
                .border_color(self.ring(colors)),
            Kind::Team(color) => {
                // The edge lies outside the dot, so the dot keeps its size.
                let edged = self.on == MarkOn::Ground && !edge.is_transparent();
                mark.bg(color).when(edged, |this| {
                    this.child(
                        div()
                            .debug_selector(|| "fp-vault-mark-edge".into())
                            .absolute()
                            .top(px(-EDGE))
                            .left(px(-EDGE))
                            .right(px(-EDGE))
                            .bottom(px(-EDGE))
                            .rounded_full()
                            .border(px(EDGE))
                            .border_color(edge),
                    )
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;

    /// A mark explains nothing by itself: what it stands beside names the
    /// vault, so the mark writes no node.
    #[gpui::test]
    fn a_mark_says_nothing(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, cx| {
            let teal = cx.ds().colors.team_teal.hsla;
            div()
                .children([
                    VaultMark::own(),
                    VaultMark::shared(),
                    VaultMark::team(teal),
                    VaultMark::other(),
                ])
                .into_any_element()
        });
        assert_eq!(said, []);
    }

    /// A shared vault is told from one's own by its form, in one color as
    /// everything around it. Both stand in the same line.
    #[gpui::test]
    fn a_shared_vault_has_two_rings(cx: &mut TestAppContext) {
        let mut drawn = |is_shared: bool| {
            let cx = probe::window(cx, move |_, _| {
                let mark = VaultMark::of_vault(is_shared);
                div().flex().child(mark).into_any_element()
            });
            let mark = cx.debug_bounds("fp-vault-mark").expect("the mark");
            let rings = cx.update(|window, _| {
                let quads = window.painted_quads();
                let round = quads.iter().filter(|quad| quad.border_widths.top.0 > 0.);
                round.count()
            });
            (rings, mark.size)
        };
        let (own, shared) = (drawn(false), drawn(true));
        // One ring is painted in parts.
        assert!(own.0 > 0);
        assert_eq!(shared.0, 2 * own.0);
        assert_eq!(own.1.height, shared.1.height);
        assert!(shared.1.width > own.1.width);
    }
}
