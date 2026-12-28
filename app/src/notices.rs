//! Notifications of Windows. A locked screen shows them, so their text says nothing private.

use std::time::Duration;

use domain::Id;
use engine::{Subscription, Update};
use store::Status;
#[cfg(windows)]
use tauri::{AppHandle, Manager};
use tokio::time::{Instant, timeout_at};

/// The replies that end in this time become one notification.
const TOGETHER: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    /// Of this conversation, or of several and this is the last one.
    ReplyEnded(Id),
    StillOpen,
}

impl Notice {
    /// `'static`, so that it cannot hold a title or a message.
    fn text(self) -> &'static str {
        match self {
            Self::ReplyEnded(_) => "Ha terminado una respuesta",
            Self::StillOpen => "vibeHarness sigue abierto junto al reloj",
        }
    }
}

/// Tells the end of the replies that the user is not looking at.
pub(crate) async fn announce(
    mut updates: Subscription,
    in_front: impl Fn() -> bool,
    show: impl Fn(Notice),
) {
    let unseen = |update| ended(&update).filter(|_| !in_front());
    loop {
        let Some(mut last) = unseen(updates.next().await) else {
            continue;
        };
        let end = Instant::now() + TOGETHER;
        while let Ok(update) = timeout_at(end, updates.next()).await {
            last = unseen(update).unwrap_or(last);
        }
        if !in_front() {
            show(Notice::ReplyEnded(last));
        }
    }
}

/// The conversation, if its reply ended by itself.
fn ended(update: &Update) -> Option<Id> {
    match update {
        Update::TurnChanged {
            instance_id,
            status: Status::Completed | Status::Failed,
            ..
        } => Some(*instance_id),
        _ => None,
    }
}

/// A click opens the window, in the conversation of the notification.
#[cfg(windows)]
pub(crate) fn show(app: &AppHandle, notice: Notice) {
    use crate::{background, chat::Chat, log, status::Database};
    use tauri_winrt_notification::Toast;

    // The installer gives this identifier to the shortcut of the app. Without it, Windows shows
    // nothing.
    let toast = Toast::new(&app.config().identifier).title(notice.text());
    let app = app.clone();
    let toast = toast.on_activated(move |_| {
        background::open(&app);
        if let Notice::ReplyEnded(id) = notice {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                app.state::<Chat>()
                    .bring(&app.state::<Database>(), id)
                    .await;
            });
        }
        Ok(())
    });
    let (level, event) = match toast.show() {
        Ok(()) => (log::Level::Info, "notice_shown"),
        Err(_) => (log::Level::Error, "notice_failed"),
    };
    log::write(level, event, &[]);
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use engine::Updates;
    use tokio::time::{advance, timeout};

    use super::*;

    fn ended(instance_id: Id, status: Status) -> Update {
        Update::TurnChanged {
            instance_id,
            turn_id: Id::new(),
            status,
            refusal: None,
        }
    }

    /// Runs `events`, with their seconds from the start, and returns the notifications.
    /// `in_front` says if the window is in front in each second.
    async fn told(events: Vec<(u64, Update)>, in_front: impl Fn(u64) -> bool) -> Vec<Notice> {
        let updates = Updates::default();
        let second = Cell::new(0);
        let shown = RefCell::new(Vec::new());
        let work = announce(
            updates.subscribe(),
            || in_front(second.get()),
            |notice| shown.borrow_mut().push(notice),
        );
        let clock = async {
            for now in 0..30 {
                second.set(now);
                for (at, update) in &events {
                    if *at == now {
                        updates.publish(update.clone());
                    }
                }
                tokio::task::yield_now().await;
                advance(Duration::from_secs(1)).await;
            }
        };
        tokio::select! {
            () = work => {}
            () = clock => {}
        }
        shown.into_inner()
    }

    #[tokio::test(start_paused = true)]
    async fn an_end_is_told_only_if_the_window_is_not_in_front() {
        let chat = Id::new();
        for status in [Status::Completed, Status::Failed] {
            let event = || vec![(0, ended(chat, status))];
            assert_eq!(told(event(), |_| true).await, []);
            assert_eq!(told(event(), |_| false).await, [Notice::ReplyEnded(chat)]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn what_the_user_saw_is_not_told() {
        let event = || vec![(1, ended(Id::new(), Status::Completed))];
        // The user leaves just after the end, or comes back before the notification.
        assert_eq!(told(event(), |second| second < 2).await, []);
        assert_eq!(told(event(), |second| second > 2).await, []);
    }

    #[tokio::test(start_paused = true)]
    async fn only_the_end_of_a_reply_is_told() {
        let chat = Id::new();
        let events = vec![
            (0, ended(chat, Status::Running)),
            (0, ended(chat, Status::Stopped)),
            (0, ended(chat, Status::Interrupted)),
            (0, Update::QueueChanged { instance_id: chat }),
            (0, Update::Reset),
        ];
        assert_eq!(told(events, |_| false).await, []);
    }

    #[tokio::test(start_paused = true)]
    async fn several_ends_in_a_short_time_are_one() {
        let ids: Vec<_> = (0..4).map(|_| Id::new()).collect();
        let events = [0, 2, 4, 10]
            .into_iter()
            .zip(&ids)
            .map(|(at, id)| (at, ended(*id, Status::Completed)));
        assert_eq!(
            told(events.collect(), |_| false).await,
            [Notice::ReplyEnded(ids[2]), Notice::ReplyEnded(ids[3])]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn many_ends_do_not_delay_the_notification() {
        let updates = Updates::default();
        let (sender, mut shown) = tokio::sync::mpsc::unbounded_channel();
        let subscription = updates.subscribe();
        tokio::spawn(announce(
            subscription,
            || false,
            move |notice| {
                let _ = sender.send(notice);
            },
        ));
        tokio::spawn(async move {
            loop {
                updates.publish(ended(Id::new(), Status::Completed));
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        timeout(TOGETHER * 2, shown.recv()).await.unwrap().unwrap();
    }

    #[test]
    fn the_texts_are_always_the_same() {
        assert_eq!(
            Notice::ReplyEnded(Id::new()).text(),
            "Ha terminado una respuesta"
        );
        assert_eq!(
            Notice::StillOpen.text(),
            "vibeHarness sigue abierto junto al reloj"
        );
    }
}
