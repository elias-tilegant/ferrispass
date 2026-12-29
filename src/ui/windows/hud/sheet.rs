//! What the display shows, put together from its parts. It knows no window and
//! does nothing itself, so the design gallery draws it as well.

use std::rc::Rc;

use gpui::{App, ClickEvent, IntoElement, RenderOnce, SharedString, Window};

use crate::tr;
use crate::ui::ds::components::hud::{Hud, HudSign};
use crate::ui::ds::components::{AccessibilityId, Button};
use crate::ui::vm::hud::{Help, Said};

/// The button somebody clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Help(Help),
    Ok,
    /// What the countdown counts to is not to be typed.
    Cancel,
}

type Pressed = Rc<dyn Fn(Press, &ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct HudSheet {
    said: Said,
    heard: SharedString,
    pressed: Pressed,
}

impl HudSheet {
    pub fn new(
        said: Said,
        pressed: impl Fn(Press, &ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            heard: said.whole(),
            said,
            pressed: Rc::new(pressed),
        }
    }

    /// What VoiceOver heard when a countdown began.
    pub fn heard(mut self, heard: SharedString) -> Self {
        self.heard = heard;
        self
    }
}

impl RenderOnce for HudSheet {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let said = self.said;
        let sign = match said {
            Said::Typed | Said::PasswordToPaste => HudSign::Done,
            Said::Starts(_) => HudSign::Types,
            Said::Not(_) => HudSign::Failed,
        };
        let on = |press: Press| {
            let pressed = self.pressed.clone();
            move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                pressed(press, event, window, cx)
            }
        };
        let hud = Hud::new("hud", sign, said.what())
            .helps(said.helps())
            .says(self.heard);
        match said {
            Said::Typed => return hud,
            Said::Starts(_) => {
                return hud.button(
                    Button::secondary("cancel", tr!("common.cancel"))
                        .accessibility_id(AccessibilityId::new("hud", "cancel", 0))
                        .on_click(on(Press::Cancel)),
                );
            }
            Said::PasswordToPaste | Said::Not(_) => {}
        }
        let hud = match said.help() {
            Some(help) => hud.button(
                Button::secondary("help", help.label())
                    .accessibility_id(AccessibilityId::new("hud", "help", 0))
                    .on_click(on(Press::Help(help))),
            ),
            None => hud,
        };
        hud.button(
            Button::secondary("ok", tr!("hud.ok"))
                .accessibility_id(AccessibilityId::new("hud", "ok", 0))
                .on_click(on(Press::Ok)),
        )
    }
}
