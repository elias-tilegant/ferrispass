//! The small display that floats over another app after typing, with
//! everything it can say. The corner and the shadow, which macOS draws around
//! the window, are drawn here.

use ferrispass::ui::ds::ActiveTokens as _;
use ferrispass::ui::ds::components::box_shadows;
use ferrispass::ui::ds::components::hud::Hud;
use ferrispass::ui::ds::typography::u;
use ferrispass::ui::vm::hud::{AppName, Said, Why};
use ferrispass::ui::windows::hud::HudSheet;
use gpui::{App, Div, InteractiveElement as _, ParentElement as _, Styled as _, div, px};

use crate::pages::caption;

/// Everything the display can say, with a name for each.
pub fn all() -> Vec<(&'static str, Said)> {
    let [app, long_name] = AppName::samples();
    let failures = [
        ("stopped", Why::Stopped(None)),
        ("stopped-by", Why::Stopped(Some(app))),
        ("stopped-by-a-long-name", Why::Stopped(Some(long_name))),
        ("not-allowed", Why::NotAllowed),
        ("locked", Why::Locked),
        ("none-fits", Why::NoneFits),
        ("no-title", Why::NoTitle),
        ("several-fit", Why::SeveralFit),
        ("browser", Why::InABrowser),
        ("browser-held-back", Why::NotUsedInABrowser),
        ("no-window", Why::NoWindow),
        ("own-window", Why::OwnWindow),
        ("quick-access-is-open", Why::QuickAccessIsOpen),
        ("not-set-up", Why::NotSetUp),
        ("entry-gone", Why::EntryGone),
        ("no-password", Why::NoPassword),
        ("turned-off", Why::TurnedOff),
        ("order", Why::OrderNotUnderstood),
        ("failed", Why::Failed),
    ];
    let mut all = vec![
        ("typed", Said::Typed),
        ("password-to-paste", Said::PasswordToPaste),
        ("starts", Said::Starts(3)),
        ("starts-one", Said::Starts(1)),
    ];
    all.extend(failures.map(|(name, why)| (name, Said::Not(why))));
    all
}

/// The display as the window shows it.
pub fn window(name: &'static str, said: Said, cx: &App) -> Div {
    div().flex().child(
        div()
            .id(name)
            .flex_none()
            .rounded(px(16.))
            .bg(Hud::surface(cx))
            .shadow(box_shadows(&cx.ds().colors.floating))
            .child(HudSheet::new(said, |_, _, _, _| {})),
    )
}

pub fn page(cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(u(32.))
        .children(all().into_iter().map(|(name, said)| {
            div()
                .flex()
                .flex_col()
                .gap(u(8.))
                .child(caption(name))
                .child(window(name, said, cx))
        }))
}
