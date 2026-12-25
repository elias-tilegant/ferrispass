//! What came by itself and that somebody has to know, on a slip of paper under
//! the sheet and at the foot of the lock screen. The state keeps the notices;
//! this is how one of them is shown, and what its buttons do.
//!
//! A vault without an entry has no list whose head could answer, so the slip
//! does that as well. Such an answer belongs to the window and not to the
//! state: it can name something out of the vault, and goes with it.
//!
//! It never takes the keyboard. Escape closes it only while the keyboard is on
//! it, and in both places Escape means something else otherwise.
//!
//! It comes by itself, under a hand that is about to press something else, and
//! the next one lies in the place of the one before. So a press means it only
//! if this notice was there long enough to be read when the press began.

use std::path::Path;
use std::time::Instant;

use gpui::{
    App, ClickEvent, Context, DispatchPhase, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, ParentElement as _, Pixels, SharedString,
    Styled as _, Subscription, Window, canvas, div, px,
};

use super::MainView;
use super::on_screen::Drawn;
use crate::app::actions::{CancelUnlock, MainEscape, notify_main_window};
use crate::app::{About, AppState, InTheWay, Notice};
use crate::platform::finder;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{
    GROUND_MARGIN, LiesOn, QuietVerb, Slip, Tool, sidebar_width,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::vm::settings::vault::not_removed;
use crate::ui::windows::press::Presses;

/// The slip of the main window, on whichever of its screens.
pub(crate) struct Notices {
    state: Entity<AppState>,
    /// Tells whether the keyboard is on it. It is never given to it.
    focus: FocusHandle,
    /// The keyboard on one of its buttons. Each verb has its own, so that it
    /// never goes from one to the other by itself.
    cross: FocusHandle,
    shows: FocusHandle,
    removes: FocusHandle,
    /// The number of the first notice that waits, once it was shown, and the
    /// screen it came on. None after it has made room for an answer: it is
    /// not new when it is back.
    came: Option<(u64, Option<LiesOn>)>,
    /// The number of the last of those that a frame has shown.
    read: Option<u64>,
    /// The answer to what somebody has just done, before every notice.
    answer: Option<Notice>,
    answers: u64,
    /// What the last slip said, and from when on a press means it.
    drawn: Drawn<Notice>,
    /// The frame on the screen has a slip.
    has_slip: bool,
    /// The frame before had one.
    had_slip: bool,
    presses: Presses<()>,
    /// The notice that lay there at the first half of a double click.
    first_half_on: Option<u64>,
    _keys: Subscription,
}

/// The slip as it lies there, with its margins.
pub(crate) struct Laid {
    slip: gpui::AnyElement,
    height: Pixels,
}

impl Laid {
    /// How much of the window it takes, with the margin under it.
    pub(crate) fn height(&self) -> Pixels {
        self.height
    }

    pub(crate) fn into_element(self) -> gpui::AnyElement {
        self.slip
    }
}

impl Notices {
    pub(crate) fn new(state: Entity<AppState>, window: &Window, cx: &mut Context<Self>) -> Self {
        let (this, this_window) = (cx.weak_entity(), window.window_handle());
        // As a key goes down, before its command runs.
        let keys = cx.intercept_keystrokes(move |_, window, cx| {
            if window.window_handle() == this_window {
                let now = cx.background_executor().now();
                let _ = this.update(cx, |notices, _| notices.presses.key_down(now));
            }
        });
        Self {
            state,
            focus: cx.focus_handle(),
            cross: cx.focus_handle(),
            shows: cx.focus_handle(),
            removes: cx.focus_handle(),
            came: None,
            read: None,
            answer: None,
            answers: 0,
            drawn: Drawn::default(),
            has_slip: false,
            had_slip: false,
            presses: Presses::default(),
            first_half_on: None,
            _keys: keys,
        }
    }

    /// Hears every press of the mouse in the window before anything else does.
    /// It is drawn with every frame, before the slip.
    pub(crate) fn hears_presses(this: &Entity<Self>) -> impl IntoElement + use<> {
        let this = this.clone();
        canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                this.update(cx, |notices, _| {
                    notices.had_slip = std::mem::take(&mut notices.has_slip);
                });
                window.on_mouse_event(move |press: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && press.button == MouseButton::Left {
                        let now = cx.background_executor().now();
                        let is_meant = this.update(cx, |it, _| it.mouse_down(press, now));
                        if !is_meant {
                            cx.stop_propagation();
                        }
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    /// The window answers in the place of the list, or its answer is over.
    /// Each has a number of its own, so that the same words are read out once
    /// more. Those of the state count up, and these count down.
    pub(super) fn answers(&mut self, words: Option<SharedString>, cx: &mut Context<Self>) {
        if words.is_none() && self.answer.is_none() {
            return;
        }
        self.forget_the_answer();
        // What was read stays read, whatever lies on the screen by now.
        let was_read = self.came.filter(|(number, _)| self.read == Some(*number));
        self.came = was_read.map(|(number, _)| (number, None));
        self.answer = words.map(|text| {
            self.answers += 1;
            Notice {
                number: u64::MAX - self.answers,
                text,
                about: About::Nothing,
            }
        });
        self.changed(cx);
    }

    /// What the last frame showed of it goes as well: it can name something
    /// out of the vault. A press that is on its way then means nothing.
    fn forget_the_answer(&mut self) {
        let answer = self.answer.take();
        if answer.is_some() && self.drawn.what() == answer.as_ref() {
            self.drawn = Drawn::default();
        }
    }

    pub(super) fn has_an_answer(&self) -> bool {
        self.answer.is_some()
    }

    /// The window looks after the slip and the keyboard whenever the state
    /// changes.
    fn changed(&self, cx: &mut Context<Self>) {
        self.state.update(cx, |_, cx| cx.notify());
    }

    /// What there is to say on this screen, and how many wait with it.
    fn first<'a>(&'a self, on: LiesOn, cx: &'a App) -> Option<(&'a Notice, usize)> {
        let answer = self.answer.as_ref().filter(|_| on == LiesOn::Ground);
        let answer = answer.map(|answer| (answer, 1));
        answer.or_else(|| self.state.read(cx).notice())
    }

    /// Somebody has read it.
    fn close(&mut self, number: u64, cx: &mut Context<Self>) {
        if self.answer.as_ref().is_some_and(|it| it.number == number) {
            self.forget_the_answer();
            return self.changed(cx);
        }
        self.state
            .update(cx, |state, cx| state.close_notice(number, cx));
    }

    fn on_the_screen(&self) -> Option<&Notice> {
        self.drawn.what().filter(|_| self.has_slip)
    }

    /// Whether the press means anything in the window. The second half of a
    /// double click does not once the slip of its first half is gone, or
    /// another one lies there: everything has moved under it.
    fn mouse_down(&mut self, press: &MouseDownEvent, now: Instant) -> bool {
        let lies_there = self.on_the_screen().map(|notice| notice.number);
        if press.click_count > 1 {
            if self.first_half_on != lies_there {
                return false;
            }
        } else {
            self.first_half_on = lies_there;
        }
        self.presses.mouse_down(press, now, None);
        true
    }

    /// Whether a press on the slip of this screen that began at `at` means what
    /// there is to say now.
    fn is_meant(&self, on: LiesOn, at: Instant, cx: &App) -> bool {
        let notice = self.first(on, cx).map(|(notice, _)| notice);
        self.drawn.is_meant(notice, at)
    }

    /// The same for `click`.
    fn means_it(this: &Entity<Self>, on: LiesOn, click: &ClickEvent, cx: &App) -> bool {
        let (it, now) = (this.read(cx), cx.background_executor().now());
        it.is_meant(on, it.presses.began(click, now).at, cx)
    }

    /// Escape, with the keyboard on the slip.
    fn escape(this: &Entity<Self>, on: LiesOn, number: u64, cx: &mut App) {
        let it = this.read(cx);
        let pressed_at = it.presses.key_went_down_at();
        if pressed_at.is_some_and(|at| it.is_meant(on, at, cx)) {
            this.update(cx, |it, cx| it.close(number, cx));
        }
    }

    /// After every change of the state, while the window shows `on`. Whether
    /// the keyboard was on a slip that is gone now, and needs another place. On
    /// a verb that the slip no longer has it goes to the cross.
    pub(crate) fn follow(
        &mut self,
        on: LiesOn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let waits = self.state.read(cx).notice();
        let waits = waits.map(|(notice, _)| notice.number);
        if self.came.map(|(number, _)| number) != waits {
            let first = self.first(on, cx).map(|(notice, _)| notice.number);
            let shown = first.filter(|_| first == waits);
            self.came = shown.map(|number| (number, Some(on)));
        }
        let Some((notice, _)) = self.first(on, cx) else {
            return self.has_the_keyboard(window, cx);
        };
        let does = Does::about(&notice.about);
        let shows = matches!(does, Some(Does::Show(_)));
        let removes = matches!(does, Some(Does::Remove(_)));
        if (!shows && self.shows.is_focused(window))
            || (!removes && self.removes.is_focused(window))
        {
            window.focus(&self.cross, cx);
        }
        false
    }

    pub(crate) fn has_the_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// Notes that `notice` is in the frame that is drawn now.
    fn notes_the_frame(this: &Entity<Self>, notice: &Notice) -> impl IntoElement + use<> {
        let (this, notice) = (this.clone(), notice.clone());
        let paint = move |_, _: (), _: &mut Window, cx: &mut App| {
            this.update(cx, |notices, cx| {
                if !notices.had_slip {
                    notices.drawn = Drawn::default();
                }
                if notices.answer.as_ref() != Some(&notice) {
                    notices.read = Some(notice.number);
                }
                let now = cx.background_executor().now();
                notices.drawn.shows(Some(notice), QUESTION_RESTS, now);
                notices.has_slip = true;
            });
        };
        canvas(|_, _, _| {}, paint).absolute().size_0()
    }

    /// The slip in a room that is `wide`, or nothing if there is nothing to
    /// say.
    pub(crate) fn laid(
        this: &Entity<Self>,
        on: LiesOn,
        wide: Pixels,
        window: &Window,
        cx: &App,
    ) -> Option<Laid> {
        let notices = this.read(cx);
        let (notice, waiting) = notices.first(on, cx)?;
        let number = notice.number;
        let is_answer = notices.answer.as_ref() == Some(notice);
        let it = this.clone();
        let tool = Tool::new("notice-close", FpIcon::Close, tr!("notice.close"))
            .focus_handle(notices.cross.clone())
            .on_click(move |click, _, cx| {
                if Self::means_it(&it, on, click, cx) {
                    it.update(cx, |it, cx| it.close(number, cx));
                }
            });
        // By its number, so that VoiceOver reads the same words once more when
        // they are the answer to a press.
        let (id, name) = (("notice", number), tr!("notice.name"));
        let slip = Slip::new(id, on, name, notice.text.clone(), tool)
            .read_out(is_answer || notices.came == Some((number, Some(on))))
            .verb(verb(this, on, &notice.about, cx))
            .count((waiting > 1).then(|| tr!("notice.count", count = waiting)))
            .track_focus(&notices.focus);
        let height = slip.height(wide, window) + px(GROUND_MARGIN);
        let (main, locked) = (this.clone(), this.clone());
        let slip = div()
            .w_full()
            .on_action(move |_: &MainEscape, _, cx| Self::escape(&main, on, number, cx))
            .on_action(move |_: &CancelUnlock, _, cx| Self::escape(&locked, on, number, cx))
            .child(Self::notes_the_frame(this, notice))
            .child(slip)
            .into_any_element();
        Some(Laid { slip, height })
    }
}

/// The one thing to do about a notice.
enum Does<'a> {
    Show(&'a Path),
    Remove(&'a Path),
}

impl<'a> Does<'a> {
    /// A vault that is still connected has none without a file: its settings
    /// lead on from there.
    fn about(about: &'a About) -> Option<Self> {
        match about {
            About::File(file)
            | About::StillListed {
                file: Some(InTheWay { file, .. }),
                ..
            }
            | About::StillConnected {
                file: Some(InTheWay { file, .. }),
                ..
            } => Some(Self::Show(file)),
            About::StillListed { vault, file: None } => Some(Self::Remove(vault)),
            About::StillConnected { file: None, .. }
            | About::Nothing
            | About::Waits(_)
            | About::Lock
            | About::Settings => None,
        }
    }
}

fn verb(this: &Entity<Notices>, on: LiesOn, about: &About, cx: &App) -> Option<QuietVerb> {
    let it = this.clone();
    let notices = this.read(cx);
    let state = notices.state.clone();
    Some(match Does::about(about)? {
        Does::Show(file) => {
            let file = file.to_path_buf();
            QuietVerb::new("notice-show", tr!("vault_settings.file.show"))
                .focus_handle(notices.shows.clone())
                .on_click(move |click, window, cx| {
                    if Notices::means_it(&it, on, click, cx) {
                        show(&state, &file, window, cx);
                    }
                })
        }
        Does::Remove(vault) => {
            let vault = vault.to_path_buf();
            QuietVerb::new("notice-again", tr!("vault_settings.remove.again"))
                .focus_handle(notices.removes.clone())
                .on_click(move |click, _, cx| {
                    if Notices::means_it(&it, on, click, cx) {
                        remove_again(&state, &vault, cx);
                    }
                })
        }
    })
}

/// Without the file there is nothing to say any more. If its whole folder is
/// not there, such as one on a stick, that is said where answers stand.
fn show(state: &Entity<AppState>, file: &Path, window: &mut Window, cx: &mut App) {
    if finder::can_show(file) {
        return finder::show(file, cx);
    }
    let is_settled = state.update(cx, |state, cx| state.look_after_notices(cx));
    if !is_settled {
        notify_main_window(Some(window), tr!("start.existing.not_reached"), cx);
    }
}

/// The same as in the settings of the vault, where somebody has said yes to it
/// already. If it does not even begin, the slip says why.
fn remove_again(state: &Entity<AppState>, vault: &Path, cx: &mut App) {
    state.update(cx, |state, cx| {
        let Err(why) = state.remove_vault(vault, cx) else {
            return;
        };
        let name = state.name_in_the_list(vault);
        let not_now = tr!("vault_settings.remove.not_now", vault = name);
        let (vault, file) = (vault.to_path_buf(), None);
        let says = format!("{not_now} {}", not_removed(why));
        state.answer_in_the_notice(says, About::StillListed { vault, file });
        cx.notify();
    });
}

impl MainView {
    /// The slip under the sheet, as wide as the sheet.
    pub(super) fn slip(&self, window: &Window, cx: &App) -> Option<Laid> {
        let window_width = window.viewport_size().width;
        let before = match self.has_sidebar() {
            true => sidebar_width(window_width, px(cx.ds().text_size)),
            false => px(GROUND_MARGIN),
        };
        let wide = window_width - before - px(GROUND_MARGIN);
        Notices::laid(&self.host.notices, LiesOn::Ground, wide, window, cx)
    }
}

#[cfg(test)]
mod tests;
