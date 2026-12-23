//! The question before something is done to a production system: the same
//! press again is the answer. Quick access asks it in its bar.
//!
//! The model asks, the view says when the question is on the screen
//! ([`Question::question_drawn`]), and only a press that comes
//! [`QUESTION_RESTS`] after that is an answer. A press that was on its way
//! already answers nothing. What the question is about, and what takes it
//! back, is the model's to say.

use std::time::{Duration, Instant};

/// How long the question has to stand on the screen before it takes an
/// answer.
pub const QUESTION_RESTS: Duration = Duration::from_millis(300);

/// A question about `A`: which press on which entry. No `Debug`, since that
/// can be more than a log may hold.
#[derive(Clone)]
pub struct Question<A> {
    about: A,
    /// `None` until the view has drawn it.
    drawn_at: Option<Instant>,
}

impl<A: PartialEq> Question<A> {
    pub fn new(about: A) -> Self {
        Self {
            about,
            drawn_at: None,
        }
    }

    pub fn about(&self) -> &A {
        &self.about
    }

    /// The question is on the screen at `now`. The view says so with every
    /// frame that shows it; only the first one counts.
    pub fn question_drawn(&mut self, now: Instant) {
        self.drawn_at.get_or_insert(now);
    }

    /// The question is on the page but not on the screen, since the page is
    /// scrolled past it. Its time begins anew once it can be read again.
    pub fn out_of_sight(&mut self) {
        self.drawn_at = None;
    }

    /// Whether a press at `now` that means `about` is the answer.
    pub fn is_answered_by(&self, about: &A, now: Instant) -> bool {
        self.about == *about
            && self
                .drawn_at
                .is_some_and(|drawn_at| now.saturating_duration_since(drawn_at) >= QUESTION_RESTS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the press the question is about answers it, and only once the
    /// question has been on the screen for 300 ms.
    #[test]
    fn a_question_takes_its_answer_after_300_ms_on_the_screen() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut question = Question::new("sign in to one");
        assert!(
            !question.is_answered_by(&"sign in to one", at(10_000)),
            "nobody has seen it"
        );
        question.question_drawn(at(1_000));
        question.question_drawn(at(1_200));
        assert!(!question.is_answered_by(&"sign in to one", at(1_299)));
        assert!(question.is_answered_by(&"sign in to one", at(1_300)));
        assert!(!question.is_answered_by(&"sign in to another", at(1_300)));
        question.out_of_sight();
        assert!(!question.is_answered_by(&"sign in to one", at(1_400)));
        question.question_drawn(at(1_500));
        assert!(!question.is_answered_by(&"sign in to one", at(1_799)));
        assert!(question.is_answered_by(&"sign in to one", at(1_800)));
    }
}
