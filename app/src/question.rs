//! Questions that only the core can ask: a page cannot answer them for the user.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

#[cfg(test)]
use tauri::Manager;
use tauri::{Runtime, WebviewWindow};

use crate::status::AppError;

/// After a "no", the time without questions, so that a page cannot fill the screen with them.
const PAUSE: Duration = Duration::from_secs(3);
/// A "yes" that comes sooner is a click meant for something else.
const READ: Duration = Duration::from_secs(1);

/// Allows one question at a time.
#[derive(Default)]
pub(crate) struct Asking {
    busy: AtomicBool,
    last_no: Mutex<Option<Instant>>,
    /// The answer in the tests.
    #[cfg(test)]
    pub(crate) says_no: AtomicBool,
}

pub(crate) struct Turn<'a>(&'a Asking);

impl Asking {
    pub(crate) fn start(&self, now: Instant) -> Option<Turn<'_>> {
        if self.busy.swap(true, Ordering::AcqRel) {
            return None;
        }
        let turn = Turn(self);
        let last_no = *self.last_no.lock().unwrap_or_else(PoisonError::into_inner);
        let free = last_no.is_none_or(|no| now.duration_since(no) >= PAUSE);
        free.then_some(turn)
    }
}

impl Turn<'_> {
    fn refuse(self, now: Instant) {
        let mut last_no = self
            .0
            .last_no
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *last_no = Some(now);
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::Release);
    }
}

/// Asks again while the "yes" comes too soon. `ask` also says how long the user had to read.
fn accepts(mut ask: impl FnMut() -> (Duration, bool)) -> bool {
    loop {
        let (time, yes) = ask();
        if !yes || time >= READ {
            return yes;
        }
    }
}

pub(crate) struct Question {
    pub title: String,
    pub text: String,
    /// The first button, which is the default one: an Enter by accident does nothing.
    pub no: &'static str,
    pub yes: &'static str,
}

/// Shows a system dialog over the window, and waits for the answer.
pub(crate) async fn ask<R: Runtime>(
    window: WebviewWindow<R>,
    asking: &Asking,
    question: Question,
) -> Result<bool, AppError> {
    let turn = asking
        .start(Instant::now())
        .ok_or_else(|| AppError::refused("question_busy", &"there was another question"))?;
    let wait = move || {
        accepts(|| {
            let shown = Instant::now();
            let yes = show(&window, &question);
            (shown.elapsed(), yes)
        })
    };
    let yes = tauri::async_runtime::spawn_blocking(wait).await;
    let yes = yes.map_err(|_| AppError::refused("question_failed", &"no question"))?;
    if !yes {
        turn.refuse(Instant::now());
    }
    Ok(yes)
}

#[cfg(all(windows, not(test)))]
fn show<R: Runtime>(window: &WebviewWindow<R>, question: &Question) -> bool {
    use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};

    let buttons = MessageButtons::OkCancelCustom(question.no.into(), question.yes.into());
    let answer = MessageDialog::new()
        .set_parent(window)
        .set_level(MessageLevel::Warning)
        .set_title(&question.title)
        .set_description(&question.text)
        .set_buttons(buttons)
        .show();
    answer == MessageDialogResult::Custom(question.yes.into())
}

/// Outside Windows and in the tests, the answer is "yes".
#[cfg(any(not(windows), test))]
fn show<R: Runtime>(window: &WebviewWindow<R>, question: &Question) -> bool {
    debug_assert!(
        [&question.title, &question.text]
            .iter()
            .all(|text| !text.is_empty())
    );
    debug_assert_ne!(question.no, question.yes);
    #[cfg(test)]
    if window.state::<Asking>().says_no.load(Ordering::Acquire) {
        return false;
    }
    let _ = window;
    std::thread::sleep(READ);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_a_no_there_is_a_pause() {
        let asking = Asking::default();
        let now = Instant::now();
        asking.start(now).unwrap().refuse(now);
        assert!(asking.start(now + PAUSE / 2).is_none());
        assert!(asking.start(now + PAUSE).is_some());
    }

    #[test]
    fn a_yes_without_time_to_read_asks_again() {
        // Each question: how long it is on the screen, and the answer.
        for (questions, result) in [
            (vec![(READ, true)], true),
            (vec![(READ / 2, true), (READ, true)], true),
            (vec![(READ / 2, true), (READ, false)], false),
            (vec![(READ / 2, false)], false),
        ] {
            let mut left = questions.into_iter();
            assert_eq!(accepts(|| left.next().unwrap()), result);
            assert_eq!(left.next(), None);
        }
    }
}
