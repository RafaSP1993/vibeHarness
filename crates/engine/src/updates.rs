//! Live news for the window. The database is the truth: this only says what to read again, and
//! brings the text of the replies as it is written.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use domain::{ErrorKind, Event, Id, PartBody, PartKind};
use store::{Scope, Status};
use tokio::sync::Notify;

/// The most updates that wait for a window.
const QUEUE: usize = 1_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Update {
    /// Some were lost: read again what is shown.
    Reset,
    TurnChanged {
        instance_id: Id,
        turn_id: Id,
        status: Status,
        /// Why there was no call.
        refusal: Option<Refusal>,
    },
    /// Of the messages that wait.
    QueueChanged {
        instance_id: Id,
    },
    CallStarted {
        instance_id: Id,
        turn_id: Id,
        message_id: Id,
    },
    CallFinished {
        instance_id: Id,
        turn_id: Id,
        message_id: Id,
    },
    CallFailed {
        instance_id: Id,
        turn_id: Id,
        message_id: Id,
        kind: ErrorKind,
        /// If it will be tried again.
        retry_in: Option<Duration>,
    },
    /// Another model is going to answer, only this time.
    FallbackStarted {
        instance_id: Id,
        turn_id: Id,
        from: Id,
        to: Id,
        /// Of the first model.
        kind: ErrorKind,
    },
    PartStarted {
        message_id: Id,
        position: u32,
        kind: PartKind,
    },
    PartDelta {
        message_id: Id,
        position: u32,
        /// In order inside a message, without gaps.
        fragment: u64,
        text: Fragment,
    },
    PartFinished {
        message_id: Id,
        position: u32,
    },
    BudgetWarning {
        scope: Scope,
        percent: u8,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// `limit` and `used` are calls, or millionths of a US dollar.
    Limit {
        scope: Scope,
        limit: i64,
        used: i64,
    },
    Storage,
    /// The conversation does not fit in the model.
    ContextTooLarge,
    /// The app cannot call the provider of the model.
    ModelNotAvailable,
    /// The project does not allow the provider of the model.
    ProviderNotAllowed,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Fragment(pub String);

/// Without the text, which may be private.
impl fmt::Debug for Fragment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} bytes", self.0.len())
    }
}

/// A reply that is being written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub turn_id: Id,
    pub message_id: Id,
    pub parts: Vec<PartBody>,
    /// The fragments before this one are already in `parts`.
    pub next_fragment: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SubscriptionId(pub u64);

/// Clones share the same subscriptions.
#[derive(Clone, Default)]
pub struct Updates {
    shared: Arc<Mutex<Shared>>,
}

#[derive(Default)]
struct Shared {
    last_id: u64,
    windows: HashMap<SubscriptionId, Window>,
    /// By conversation.
    live: HashMap<Id, Snapshot>,
}

#[derive(Default)]
struct Window {
    waiting: VecDeque<Update>,
    watched: HashSet<Id>,
    arrived: Arc<Notify>,
}

impl Updates {
    pub fn subscribe(&self) -> Subscription {
        let mut shared = self.lock();
        shared.last_id += 1;
        let id = SubscriptionId(shared.last_id);
        let window = Window::default();
        let arrived = window.arrived.clone();
        shared.windows.insert(id, window);
        Subscription {
            id,
            updates: self.clone(),
            arrived,
        }
    }

    /// Chooses the conversations whose text arrives.
    pub fn watch(&self, id: SubscriptionId, instances: Vec<Id>) {
        if let Some(window) = self.lock().windows.get_mut(&id) {
            window.watched = instances.into_iter().collect();
        }
    }

    /// The text until now of a reply that is being written.
    pub fn running(&self, instance_id: Id) -> Option<Snapshot> {
        self.lock().live.get(&instance_id).cloned()
    }

    /// For all the windows.
    pub fn publish(&self, update: Update) {
        self.lock().publish(&update, |_| true);
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Shared {
    /// The conversation can have another reply by now.
    fn forget(&mut self, instance_id: Id, message_id: Id) {
        let live = self.live.get(&instance_id);
        if live.is_some_and(|live| live.message_id == message_id) {
            self.live.remove(&instance_id);
        }
    }

    fn publish(&mut self, update: &Update, wants: impl Fn(&Window) -> bool) {
        for window in self.windows.values_mut().filter(|window| wants(window)) {
            if window.waiting.len() >= QUEUE {
                window.waiting.clear();
                window.waiting.push_back(Update::Reset);
            }
            window.waiting.push_back(update.clone());
            window.arrived.notify_one();
        }
    }
}

/// Dropping it ends it.
pub struct Subscription {
    id: SubscriptionId,
    updates: Updates,
    arrived: Arc<Notify>,
}

impl Subscription {
    pub fn id(&self) -> SubscriptionId {
        self.id
    }

    /// The next update. Dropping this future loses nothing.
    pub async fn next(&mut self) -> Update {
        loop {
            if let Some(update) = self.take() {
                return update;
            }
            self.arrived.notified().await;
        }
    }

    fn take(&self) -> Option<Update> {
        let mut shared = self.updates.lock();
        shared.windows.get_mut(&self.id)?.waiting.pop_front()
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.updates.lock().windows.remove(&self.id);
    }
}

/// Publishes the text of one reply, in groups.
pub(crate) struct Live {
    updates: Updates,
    instance_id: Id,
    message_id: Id,
    /// Position and text.
    pending: Option<(u32, String)>,
}

impl Live {
    pub fn start(updates: &Updates, instance_id: Id, turn_id: Id, message_id: Id) -> Self {
        let snapshot = Snapshot {
            turn_id,
            message_id,
            parts: Vec::new(),
            next_fragment: 0,
        };
        let mut shared = updates.lock();
        shared.live.insert(instance_id, snapshot);
        let started = Update::CallStarted {
            instance_id,
            turn_id,
            message_id,
        };
        shared.publish(&started, |_| true);
        Self {
            updates: updates.clone(),
            instance_id,
            message_id,
            pending: None,
        }
    }

    pub fn add(&mut self, event: &Event) {
        let message_id = self.message_id;
        match event {
            Event::PartDelta { position, text } => match &mut self.pending {
                Some((_, waiting)) => waiting.push_str(text),
                None => self.pending = Some((*position, text.clone())),
            },
            Event::PartStarted { position, kind } => {
                self.flush();
                let update = Update::PartStarted {
                    message_id,
                    position: *position,
                    kind: kind.clone(),
                };
                self.change(update, |snapshot| {
                    snapshot.parts.push(PartBody::empty(kind.clone()));
                });
            }
            Event::PartFinished { position } => {
                self.flush();
                let update = Update::PartFinished {
                    message_id,
                    position: *position,
                };
                self.change(update, |_| {});
            }
            Event::Usage(_) | Event::Finished { .. } => {}
        }
    }

    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Publishes the text that waits.
    pub fn flush(&mut self) {
        let Some((position, text)) = self.pending.take() else {
            return;
        };
        let mut shared = self.updates.lock();
        let Some(snapshot) = shared.live.get_mut(&self.instance_id) else {
            return;
        };
        let fragment = snapshot.next_fragment;
        snapshot.next_fragment += 1;
        if let Some(body) = snapshot.parts.last_mut() {
            body.push_str(&text);
        }
        let update = Update::PartDelta {
            message_id: self.message_id,
            position,
            fragment,
            text: Fragment(text),
        };
        shared.publish(&update, |window| window.watched.contains(&self.instance_id));
    }

    /// Call it once the reply is saved.
    pub fn end(mut self, last: Update) {
        self.flush();
        let mut shared = self.updates.lock();
        shared.forget(self.instance_id, self.message_id);
        shared.publish(&last, |_| true);
    }

    /// Changes the snapshot and tells it at the same time, so that no window sees only one.
    fn change(&self, update: Update, change: impl FnOnce(&mut Snapshot)) {
        let mut shared = self.updates.lock();
        if let Some(snapshot) = shared.live.get_mut(&self.instance_id) {
            change(snapshot);
        }
        shared.publish(&update, |window| window.watched.contains(&self.instance_id));
    }
}

/// Also after a panic.
impl Drop for Live {
    fn drop(&mut self) {
        let mut shared = self.updates.lock();
        shared.forget(self.instance_id, self.message_id);
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::timeout;

    use super::*;

    fn started(position: u32) -> Event {
        let kind = PartKind::Text;
        Event::PartStarted { position, kind }
    }

    fn delta(position: u32, text: &str) -> Event {
        let text = text.into();
        Event::PartDelta { position, text }
    }

    fn drain(window: &mut Subscription) -> Vec<Update> {
        let mut shared = window.updates.lock();
        let waiting = shared.windows.get_mut(&window.id).unwrap();
        waiting.waiting.drain(..).collect()
    }

    /// Does what the window does.
    fn apply(parts: &mut Vec<String>, next: &mut u64, updates: Vec<Update>) {
        for update in updates {
            match update {
                Update::PartStarted { position, .. } if position as usize == parts.len() => {
                    parts.push(String::new());
                }
                Update::PartDelta {
                    position,
                    fragment,
                    text,
                    ..
                } if fragment >= *next => {
                    assert_eq!(fragment, *next);
                    *next += 1;
                    parts[position as usize] += &text.0;
                }
                _ => {}
            }
        }
    }

    #[tokio::test]
    async fn a_reload_in_the_middle_loses_and_repeats_nothing() {
        let events = [
            started(0),
            delta(0, "On"),
            delta(0, "e"),
            Event::PartFinished { position: 0 },
            started(1),
            delta(1, "T"),
            delta(1, "w"),
            delta(1, "o"),
            Event::PartFinished { position: 1 },
        ];
        for every in 1..4 {
            for subscribed in 0..events.len() {
                for read in subscribed..events.len() {
                    let updates = Updates::default();
                    let chat = Id::new();
                    let mut live = Live::start(&updates, chat, Id::new(), Id::new());
                    let mut window = None;
                    let mut parts = Vec::new();
                    let mut next = 0;
                    for (index, event) in events.iter().enumerate() {
                        if index == subscribed {
                            let subscription = updates.subscribe();
                            updates.watch(subscription.id(), vec![chat]);
                            window = Some(subscription);
                        }
                        if index == read {
                            let snapshot = updates.running(chat).unwrap();
                            next = snapshot.next_fragment;
                            let text = |body: &PartBody| match body {
                                PartBody::Text(text) => text.clone(),
                                other => panic!("{other:?}"),
                            };
                            parts = snapshot.parts.iter().map(text).collect();
                        }
                        live.add(event);
                        if index % every == 0 {
                            live.flush();
                        }
                    }
                    live.flush();
                    apply(&mut parts, &mut next, drain(window.as_mut().unwrap()));
                    assert_eq!(parts, ["One", "Two"], "{every} {subscribed} {read}");
                }
            }
        }
    }

    #[tokio::test]
    async fn text_only_goes_to_those_who_watch() {
        let updates = Updates::default();
        let chat = Id::new();
        let (mut one, mut other) = (updates.subscribe(), updates.subscribe());
        assert_ne!(one.id(), other.id());
        updates.watch(one.id(), vec![chat]);
        updates.watch(other.id(), vec![Id::new()]);
        let message_id = Id::new();
        let mut live = Live::start(&updates, chat, Id::new(), message_id);
        live.add(&started(0));
        live.add(&delta(0, "One"));
        live.flush();
        assert_eq!(drain(&mut one).len(), 3);
        assert!(matches!(
            drain(&mut other)[..],
            [Update::CallStarted { .. }]
        ));
        // It replaces the ones before.
        updates.watch(one.id(), vec![]);
        live.add(&delta(0, "Two"));
        live.end(Update::Reset);
        assert_eq!(drain(&mut one), [Update::Reset]);
        assert_eq!(updates.running(chat), None);
    }

    #[tokio::test]
    async fn a_slow_window_gets_a_reset() {
        let updates = Updates::default();
        let mut window = updates.subscribe();
        let warning = |percent| Update::BudgetWarning {
            scope: Scope::DayCost,
            percent,
        };
        for _ in 0..QUEUE {
            updates.publish(warning(1));
        }
        assert_eq!(window.next().await, warning(1));
        updates.publish(warning(1));
        updates.publish(warning(2));
        updates.publish(warning(3));
        assert_eq!(window.next().await, Update::Reset);
        assert_eq!(window.next().await, warning(2));
        assert_eq!(window.next().await, warning(3));
        let nothing = timeout(Duration::from_millis(10), window.next()).await;
        assert!(nothing.is_err());
        // The wait that was dropped loses nothing.
        updates.publish(warning(4));
        assert_eq!(window.next().await, warning(4));
    }

    #[tokio::test]
    async fn a_closed_window_leaves_nothing() {
        let updates = Updates::default();
        let window = updates.subscribe();
        let id = window.id();
        drop(window);
        assert!(updates.lock().windows.is_empty());
        updates.watch(id, vec![Id::new()]);
        updates.publish(Update::Reset);
        assert!(updates.lock().windows.is_empty());
    }

    #[test]
    fn an_update_does_not_print_its_text() {
        let update = Update::PartDelta {
            message_id: Id::new(),
            position: 0,
            fragment: 0,
            text: Fragment("SECRET".into()),
        };
        assert!(!format!("{update:?}").contains("SECRET"));
    }
}
