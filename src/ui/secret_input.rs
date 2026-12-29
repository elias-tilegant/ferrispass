use std::collections::HashMap;

use gpui::{
    App, Entity, Global, InteractiveElement as _, IntoElement, Menu, MenuItem, ParentElement as _,
    RenderOnce, SharedString, Styled as _, WeakEntity, Window, div, prelude::FluentBuilder as _,
};
use gpui_component::{
    FocusableExt as _,
    input::{self, Input, InputContentType, InputState},
    native_menu::NativeMenu,
};

use crate::tr;
use crate::ui::ds::components::{
    IconButton, InputKeys as _, MoreThanOne, OneLine, forget_refused_paste, refused_paste,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::typography::{TextStyle, TextStyled as _};

/// Remembers whether a shared input was protected on its previous paint.
/// Synchronizing only on protection transitions preserves an explicit reveal
/// made through the mask toggle across ordinary re-renders.
#[derive(Default)]
struct SecretInputMaskRegistry {
    protected: HashMap<WeakEntity<InputState>, bool>,
}

impl Global for SecretInputMaskRegistry {}

/// The only items a protected field's context menu offers: putting a value in
/// and selecting it. No Copy or Cut, so the menu cannot export the secret.
/// A plain `gpui::Menu` so a test can read the items back; GPUI Kit turns it
/// into the native menu item for item.
pub(crate) fn protected_context_menu() -> Menu {
    Menu::new("").items([
        MenuItem::action(tr!("menu.edit.paste"), input::Paste),
        MenuItem::separator(),
        MenuItem::action(tr!("menu.edit.select_all"), input::SelectAll),
    ])
}

/// What a field is for, as far as its words go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Secret {
    Password,
    /// A field somebody has made themselves and hidden. All of what they copied
    /// may belong in it, such as a list of recovery codes.
    Own,
    /// A PIN, a security code or a key for one-time codes.
    Other,
}

/// Password-style input that prevents GPUI's normal Copy/Cut handlers from
/// exporting a protected value as a plain clipboard item.
#[derive(IntoElement)]
pub struct SecretInput {
    state: Entity<InputState>,
    protected: bool,
    content_type: Option<InputContentType>,
    name: Option<SharedString>,
    framed_elsewhere: Option<TextStyle>,
    in_password_field: bool,
    holds: OneLine,
}

impl SecretInput {
    pub fn new(
        state: &Entity<InputState>,
        protected: bool,
        content_type: Option<InputContentType>,
    ) -> Self {
        Self {
            state: state.clone(),
            protected,
            content_type,
            name: None,
            framed_elsewhere: None,
            in_password_field: false,
            holds: if protected {
                OneLine::Secret
            } else {
                OneLine::Words
            },
        }
    }

    /// For the key for one-time codes, which may stand on several lines.
    pub fn key_for_codes(mut self) -> Self {
        self.holds = OneLine::CodeKey;
        self
    }

    /// Takes note that `state` was made masked and holds a secret. A field
    /// that is drawn for the first time long after it was made, such as the
    /// one behind the second way of the lock screen, is not masked anew then.
    pub fn made_masked(state: &Entity<InputState>, cx: &mut App) {
        debug_assert!(state.read(cx).presentation().is_masked());
        cx.default_global::<SecretInputMaskRegistry>()
            .protected
            .insert(state.downgrade(), true);
    }

    /// What to say about a paste the field for `secret` did not take. It
    /// belongs on the line below the field, as a hint: nobody has done anything
    /// wrong.
    pub fn turned_away(
        state: &Entity<InputState>,
        secret: Secret,
        cx: &App,
    ) -> Option<SharedString> {
        Some(match (refused_paste(state, cx)?, secret) {
            (MoreThanOne::Line, Secret::Password) => tr!("common.pasted.lines"),
            (MoreThanOne::Line, Secret::Own) => tr!("common.pasted.single_line"),
            (MoreThanOne::Cell, _) | (_, Secret::Other) => tr!("common.pasted.too_much"),
        })
    }

    /// Empties the field for a lock, or because its page closes, and covers what
    /// is typed there next.
    pub fn empty(state: &Entity<InputState>, window: &mut Window, cx: &mut App) {
        state.update(cx, |state, cx| {
            state.set_masked(true, window, cx);
            state.set_value("", window, cx);
        });
        forget_refused_paste(state, cx);
    }

    /// The field's name for VoiceOver. Without one the Kit takes the
    /// placeholder.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Without an edge, a ring or a surface of its own, for a field that
    /// stands in a frame such as the design system's `CapsuleField`.
    pub fn framed_elsewhere(self) -> Self {
        self.framed_elsewhere_in(TextStyle::Body)
    }

    /// The same with the text in `style`, for a larger frame.
    pub fn framed_elsewhere_in(mut self, style: TextStyle) -> Self {
        self.framed_elsewhere = Some(style);
        self
    }

    /// The input the editor's `PasswordField` stands around while somebody
    /// types: that field has the frame and the eye, and it sets a password in
    /// letters nobody takes for each other.
    pub fn in_password_field(mut self) -> Self {
        self.in_password_field = true;
        self.framed_elsewhere()
    }
}

impl RenderOnce for SecretInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state_key = self.state.downgrade();
        let previous_protection = {
            let registry = cx.default_global::<SecretInputMaskRegistry>();
            registry
                .protected
                .retain(|state, _| state.upgrade().is_some());
            registry.protected.insert(state_key, self.protected)
        };

        if previous_protection != Some(self.protected) {
            self.state.update(cx, |state, cx| {
                state.set_masked(self.protected, window, cx);
            });
        }

        // What an empty field says is no password.
        let is_secret = self.in_password_field && !self.state.read(cx).value().is_empty();
        let input = Input::new(&self.state)
            .when_some(self.content_type, |input, content_type| {
                input.content_type(content_type)
            })
            .when_some(self.name, |input, name| input.aria_label(name))
            .when_some(self.framed_elsewhere, |input, style| {
                let style = if is_secret { TextStyle::Secret } else { style };
                input
                    .appearance(false)
                    .focus_ring(false)
                    .px_0()
                    .text_style(style)
            })
            .when(self.protected, |input| {
                let input =
                    input.context_menu(|_, _, _| NativeMenu::from(protected_context_menu()));
                if self.in_password_field {
                    input
                } else if self.framed_elsewhere.is_some() {
                    input.suffix(reveal_button(&self.state, cx))
                } else {
                    input.mask_toggle()
                }
            });

        // The library blocks Copy and Cut only while the field is masked. After a
        // reveal through the mask toggle `masked` is off and `protected` is not,
        // and this capture is the only thing between the value and the clipboard.
        div()
            .keys_of_one_line(&self.state, self.holds)
            .when(self.protected, |this| {
                this.capture_action(|_: &input::Copy, _, cx| cx.stop_propagation())
                    .capture_action(|_: &input::Cut, _, cx| cx.stop_propagation())
            })
            .child(input)
    }
}

/// The eye of a field in a frame of the design system. The one the Kit draws
/// is 12 points and has no name for VoiceOver.
fn reveal_button(state: &Entity<InputState>, cx: &App) -> impl IntoElement + use<> {
    let revealed = !state.read(cx).presentation().is_masked();
    let glyph = if revealed {
        FpIcon::EyeOff
    } else {
        FpIcon::Eye
    };
    let state = state.clone();
    div()
        .debug_selector(|| "secret-input-reveal".into())
        // A click on it leaves the caret in the field.
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .child(
            IconButton::new("reveal", glyph, crate::tr!("a11y.reveal_password"))
                .toggled(revealed)
                .on_click(move |_, window, cx| {
                    state.update(cx, |state, cx| state.toggle_masked(window, cx));
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        Action as _, AppContext as _, ClipboardItem, Context, Focusable as _, Render,
        TestAppContext, WindowHandle, px,
    };
    use gpui_component::Root;

    use crate::ui::ds::typography::u;

    const SECRET: &str = "correct horse battery staple";

    struct Form {
        field: Entity<InputState>,
        protected: bool,
        in_password_field: bool,
    }

    impl Render for Form {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let input = SecretInput::new(&self.field, self.protected, None);
            let input = if self.in_password_field {
                input.in_password_field()
            } else {
                input
            };
            div().size_full().child(input)
        }
    }

    /// A window with one `SecretInput` holding `SECRET`, focused.
    fn open_form(
        cx: &mut TestAppContext,
        protected: bool,
    ) -> (WindowHandle<Root>, Entity<InputState>) {
        open(cx, protected, false)
    }

    fn open(
        cx: &mut TestAppContext,
        protected: bool,
        in_password_field: bool,
    ) -> (WindowHandle<Root>, Entity<InputState>) {
        cx.update(gpui_component::init);
        let mut field = None;
        let window = cx.add_window(|window, cx| {
            let state = cx.new(|cx| {
                let mut state = InputState::new(window, cx);
                state.set_value(SECRET, window, cx);
                state
            });
            field = Some(state.clone());
            let form = cx.new(|_| Form {
                field: state,
                protected,
                in_password_field,
            });
            Root::new(form, window, cx)
        });
        cx.run_until_parked();
        let field = field.expect("field state");
        window
            .update(cx, |_, window, cx| {
                field.update(cx, |state, cx| state.focus(window, cx));
            })
            .unwrap();
        cx.run_until_parked();
        (window, field)
    }

    fn masked(cx: &TestAppContext, field: &Entity<InputState>) -> bool {
        field.read_with(cx, |state, _| state.presentation().is_masked())
    }

    fn value(cx: &TestAppContext, field: &Entity<InputState>) -> String {
        field.read_with(cx, |state, _| state.value().to_string())
    }

    fn focused(
        cx: &mut TestAppContext,
        window: WindowHandle<Root>,
        field: &Entity<InputState>,
    ) -> bool {
        window
            .update(cx, |_, window, cx| {
                field.read(cx).focus_handle(cx).is_focused(window)
            })
            .unwrap()
    }

    /// Every way the app lets a focused field copy or cut: the keys, and the
    /// Edit menu, which dispatches the same actions to the focused element.
    #[derive(Clone, Copy, Debug)]
    enum ExportPath {
        CopyKeys,
        CopyMenu,
        CutKeys,
        CutMenu,
    }

    const EXPORT_PATHS: [ExportPath; 4] = [
        ExportPath::CopyKeys,
        ExportPath::CopyMenu,
        ExportPath::CutKeys,
        ExportPath::CutMenu,
    ];

    /// Selects the whole value and exports it along `path`. Asserts that the
    /// field is still focused afterwards: a path that moved the focus away
    /// would leave the clipboard empty for the wrong reason.
    fn export(
        cx: &mut TestAppContext,
        window: WindowHandle<Root>,
        field: &Entity<InputState>,
        path: ExportPath,
    ) {
        match path {
            ExportPath::CopyKeys => cx.simulate_keystrokes(window.into(), "cmd-a cmd-c"),
            ExportPath::CutKeys => cx.simulate_keystrokes(window.into(), "cmd-a cmd-x"),
            ExportPath::CopyMenu => {
                cx.dispatch_action(window.into(), input::SelectAll);
                cx.dispatch_action(window.into(), input::Copy);
            }
            ExportPath::CutMenu => {
                cx.dispatch_action(window.into(), input::SelectAll);
                cx.dispatch_action(window.into(), input::Cut);
            }
        }
        assert!(focused(cx, window, field), "{path:?} moved the focus away");
    }

    /// The harness itself: an unprotected field copies and cuts along every
    /// path, so an empty clipboard in the tests below means blocked, not
    /// unreachable.
    #[gpui::test]
    fn unprotected_field_exports_along_every_path(cx: &mut TestAppContext) {
        let (window, field) = open_form(cx, false);
        assert!(!masked(cx, &field));
        for path in EXPORT_PATHS {
            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            export(cx, window, &field, path);
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some(SECRET.to_string()),
                "{path:?} does not reach the field"
            );
            // Cut empties the field; put the value back for the next path.
            window
                .update(cx, |_, window, cx| {
                    field.update(cx, |state, cx| state.set_value(SECRET, window, cx));
                })
                .unwrap();
            cx.run_until_parked();
        }
    }

    fn assert_exports_nothing(
        cx: &mut TestAppContext,
        window: WindowHandle<Root>,
        field: &Entity<InputState>,
    ) {
        for path in EXPORT_PATHS {
            export(cx, window, field, path);
            assert_eq!(
                cx.read_from_clipboard(),
                None,
                "{path:?} exported the value"
            );
            assert_eq!(value(cx, field), SECRET, "{path:?} removed the value");
        }
    }

    /// T0.1 (a): protected and masked.
    #[gpui::test]
    fn masked_protected_field_exports_nothing(cx: &mut TestAppContext) {
        let (window, field) = open_form(cx, true);
        assert!(masked(cx, &field), "a protected field starts masked");
        assert_exports_nothing(cx, window, &field);
    }

    /// T0.1 (b): protected, revealed through the mask toggle. Here the
    /// library no longer blocks anything; only the capture in `render` does.
    #[gpui::test]
    fn revealed_protected_field_exports_nothing(cx: &mut TestAppContext) {
        let (window, field) = open_form(cx, true);
        window
            .update(cx, |_, window, cx| {
                // What the eye button of `mask_toggle` calls.
                field.update(cx, |state, cx| state.toggle_masked(window, cx));
            })
            .unwrap();
        cx.run_until_parked();
        assert!(
            !masked(cx, &field),
            "the reveal must survive the re-render, or this test proves nothing"
        );
        assert_exports_nothing(cx, window, &field);
    }

    /// In the password field of the editor there is no second eye, and the
    /// value leaves the input on no path either, hidden or shown.
    #[gpui::test]
    fn the_input_of_the_editor_exports_nothing(cx: &mut TestAppContext) {
        let (window, field) = open(cx, true, true);
        for shown in [false, true] {
            if shown {
                window
                    .update(cx, |_, window, cx| {
                        field.update(cx, |state, cx| state.toggle_masked(window, cx));
                    })
                    .unwrap();
                cx.run_until_parked();
            }
            assert_eq!(masked(cx, &field), !shown);
            assert_exports_nothing(cx, window, &field);
        }
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
        assert_eq!(cx.debug_bounds("secret-input-reveal"), None);
    }

    /// What is typed in the editor stands in the type of a secret.
    #[gpui::test]
    fn the_input_of_the_editor_sets_a_secret(cx: &mut TestAppContext) {
        let (window, field) = open(cx, false, true);
        let mut cx = gpui::VisualTestContext::from_window(window.into(), cx);
        let (text, line) = cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let line = u(TextStyle::Secret.line_height()).to_pixels(window.rem_size());
            (field.read(cx).range_to_bounds(&(0..4)), line)
        });
        let height = text.expect("the text").size.height;
        assert!((height - line).abs() < px(1.), "{height:?} for {line:?}");
    }

    /// Checks the menu the protected field hands to `Input::context_menu`.
    /// Whether `render` actually hands it over is not observable headless:
    /// `NativeMenu::show` goes straight to AppKit and is a no-op in the test
    /// window. That half stays in the manual protocol (right-click on a
    /// protected field shows only Paste and Select All).
    #[test]
    fn protected_context_menu_offers_only_paste_and_select_all() {
        let items: Vec<String> = protected_context_menu()
            .items
            .iter()
            .map(|item| match item {
                MenuItem::Action { name, action, .. } => format!("{name}={}", action.name()),
                MenuItem::Separator => "-".to_string(),
                MenuItem::Submenu(menu) => format!("submenu {}", menu.name),
                MenuItem::SystemMenu(_) => "system menu".to_string(),
            })
            .collect();
        assert_eq!(
            items,
            [
                format!("Paste={}", input::Paste.name()),
                "-".to_string(),
                format!("Select All={}", input::SelectAll.name()),
            ]
        );
    }
}
