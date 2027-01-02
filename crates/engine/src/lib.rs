//! Runs the turns of the conversations: money, calls, saving and stopping.
//! It does not know Tauri or any provider.

mod deletion;
mod health;
mod history;
#[cfg(feature = "simulated")]
pub mod simulated;
mod turn;
mod updates;
mod waiting;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use domain::{Id, Micros};
use providers::Providers;
pub use store::NewMessage;
use store::{
    ConversationError, PastTurn, ProjectError, Scope, Setup, Started, Status, Store, StoreError,
};
use tokio::sync::{Notify, watch};

use health::Health;
use history::{Context, POLICY_VERSION};
pub use updates::{Fragment, Refusal, Snapshot, Subscription, SubscriptionId, Update, Updates};

/// Between attempts to save the end of a turn.
const SLOW_RETRY: Duration = Duration::from_secs(5);
/// The most bytes of a message.
pub const MAX_MESSAGE: usize = 400_000;

#[derive(Debug, thiserror::Error)]
pub enum SendError {
    #[error("the message is empty or too long")]
    Invalid,
    #[error("the conversation does not fit in the model")]
    ContextTooLarge,
    #[error("the app cannot call the provider of the model")]
    ModelNotAvailable,
    #[error("the project does not allow the provider of the model")]
    ProviderNotAllowed,
    #[error("the app is closing")]
    Closing,
    #[error(transparent)]
    Conversation(#[from] ConversationError),
}

impl From<StoreError> for SendError {
    fn from(error: StoreError) -> Self {
        Self::Conversation(error.into())
    }
}

/// Clones share the same turns.
#[derive(Clone)]
pub struct Engine {
    store: Store,
    providers: Providers,
    updates: Updates,
    health: Health,
    state: Arc<Mutex<State>>,
    /// How many turns run.
    count: watch::Sender<usize>,
    /// There can be something to delete.
    marked: Arc<Notify>,
}

#[derive(Default)]
struct State {
    closing: bool,
    warned: Warned,
    /// By conversation.
    running: HashMap<Id, Running>,
    /// Why the last turn of a conversation made no call.
    refusals: HashMap<Id, (Id, Refusal)>,
}

#[derive(Clone)]
struct Running {
    turn_id: Id,
    /// How it must end.
    end: watch::Sender<Option<Status>>,
}

impl Engine {
    pub fn new(store: Store, providers: Providers, updates: Updates) -> Self {
        Self {
            store,
            providers,
            updates,
            health: Health::default(),
            state: Arc::default(),
            count: watch::Sender::new(0),
            marked: Arc::default(),
        }
    }

    /// Saves the message and starts its turn, or it waits for the reply that is being written. It
    /// returns before the reply.
    pub async fn send(&self, message: NewMessage) -> Result<Started, SendError> {
        if message.text.trim().is_empty() || message.text.len() > MAX_MESSAGE {
            return Err(SendError::Invalid);
        }
        let engine = self.clone();
        whole(async move {
            engine.check_open()?;
            // The same message again was already accepted.
            if !engine.store.is_message(message.id).await? {
                engine.check_fits(&message).await?;
            }
            let instance_id = message.instance_id;
            let started = engine.store.send(message).await?;
            match started {
                Started::New { turn_id } => engine.start(turn_id, instance_id).await,
                Started::Waiting => engine.queue_changed(instance_id),
                Started::Repeated { .. } => {}
            }
            Ok(started)
        })
        .await
    }

    /// Asks again for the reply of the last turn. With a model, the conversation goes on with it.
    pub async fn retry(&self, turn_id: Id, model_id: Option<Id>) -> Result<(), SendError> {
        let engine = self.clone();
        whole(async move {
            engine.check_open()?;
            let instance_id = engine.store.retry_turn(turn_id).await?;
            let checked = async {
                let turns = history::to_answer(engine.store.history(instance_id).await?);
                let context = engine.context(instance_id, model_id).await?;
                context.check_size(&turns)?;
                if let Some(model_id) = model_id {
                    engine.store.change_model(instance_id, model_id).await?;
                }
                Ok(())
            };
            let checked: Result<(), SendError> = checked.await;
            if let Err(error) = checked {
                let save = || engine.store.finish_turn(turn_id, Status::Failed);
                turn::insist(save).await?;
                return Err(error);
            }
            engine.start(turn_id, instance_id).await;
            Ok(())
        })
        .await
    }

    /// Where the windows subscribe.
    pub fn updates(&self) -> &Updates {
        &self.updates
    }

    /// Ends the reply and keeps its text. If it had already ended, it does nothing.
    pub fn stop(&self, turn_id: Id) {
        for turn in self.state().running.values() {
            if turn.turn_id == turn_id {
                turn.end.send_replace(Some(Status::Stopped));
            }
        }
    }

    /// Also between two calls of the same turn.
    pub fn is_running(&self, instance_id: Id) -> bool {
        self.state().running.contains_key(&instance_id)
    }

    /// A reply is being written in some conversation.
    pub fn is_busy(&self) -> bool {
        *self.count.borrow() > 0
    }

    /// The last turn of the conversation, if something refused its call. A restart forgets it.
    pub fn refusal(&self, instance_id: Id) -> Option<(Id, Refusal)> {
        self.state().refusals.get(&instance_id).copied()
    }

    /// Ends every turn and saves its text. No other can start.
    pub async fn shut_down(&self) {
        {
            let mut state = self.state();
            state.closing = true;
            for turn in state.running.values() {
                // The user can have stopped it just before.
                turn.end.send_if_modified(|end| {
                    let changes = end.is_none();
                    end.get_or_insert(Status::Interrupted);
                    changes
                });
            }
        }
        let _ = self.count.subscribe().wait_for(|count| *count == 0).await;
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn check_open(&self) -> Result<(), SendError> {
        if self.state().closing {
            Err(SendError::Closing)
        } else {
            Ok(())
        }
    }

    /// Refuses a message that does not fit in the model with its conversation.
    async fn check_fits(&self, message: &NewMessage) -> Result<(), SendError> {
        let question = self.store.question(message).await?;
        let mut turns = self.store.history(message.instance_id).await?;
        turns.push(PastTurn {
            question,
            reply: None,
        });
        let context = self.context(message.instance_id, message.model_id);
        context.await?.check_size(&turns)
    }

    /// What the next call uses. `model_id` is the new one, if it changes.
    async fn context(&self, instance_id: Id, model_id: Option<Id>) -> Result<Context, SendError> {
        let instance = self.store.instance(instance_id).await?;
        let instance = instance.ok_or(ConversationError::NotFound)?;
        let model = self
            .store
            .model(model_id.unwrap_or(instance.model_id))
            .await?;
        let model = model.ok_or(ConversationError::UnknownModel)?;
        let instructions = self.store.instructions(instance.project_id).await;
        let instructions = instructions.map_err(|error| match error {
            ProjectError::Store(error) => error.into(),
            _ => ConversationError::NotFound,
        })?;
        let provider = self.providers.get(&model.provider);
        let provider = provider.ok_or(SendError::ModelNotAvailable)?;
        let allowed = self.store.is_allowed(instance.project_id, &model.provider);
        if !allowed.await? {
            return Err(SendError::ProviderNotAllowed);
        }
        Ok(Context {
            provider,
            setup: Setup {
                model_id: model.id,
                prompt_version: POLICY_VERSION,
                instruction_version: (instructions.version > 0).then_some(instructions.version),
            },
            model,
            instructions: Some(instructions.body).filter(|text| !text.trim().is_empty()),
            labels: instance.labels,
            plain: false,
        })
    }

    /// What the project uses if `model_id` is down. `None` without any that can answer.
    async fn fallback(&self, instance_id: Id, model_id: Id) -> Option<Context> {
        let instance = self.store.instance(instance_id).await.ok()??;
        let project = self.store.project_providers(instance.project_id).await;
        let fallback = project.ok()?.fallback.filter(|id| *id != model_id)?;
        self.context(instance_id, Some(fallback)).await.ok()
    }

    /// Runs a turn that is already open, and the ones of the messages that wait.
    async fn start(&self, turn_id: Id, instance_id: Id) {
        let Some(mut turn) = self.open(turn_id, instance_id).await else {
            return;
        };
        let engine = self.clone();
        tokio::spawn(async move {
            loop {
                let next = engine.run(&turn, instance_id).await;
                // Before counting the end, so that closing waits for the next one.
                let next = match next {
                    Some(id) => engine.open(id, instance_id).await,
                    None => None,
                };
                engine.count.send_modify(|count| *count -= 1);
                match next {
                    Some(next) => turn = next,
                    None => return,
                }
            }
        });
    }

    /// `None` if the app is closing. Then the turn ends.
    async fn open(&self, turn_id: Id, instance_id: Id) -> Option<Running> {
        let turn = Running {
            turn_id,
            end: watch::Sender::new(None),
        };
        let open = {
            let mut state = self.state();
            if !state.closing {
                state.running.insert(instance_id, turn.clone());
                state.refusals.remove(&instance_id);
                self.count.send_modify(|count| *count += 1);
                self.turn_changed(instance_id, turn_id, Status::Running, None);
            }
            !state.closing
        };
        if !open {
            // If it is not saved, the next start of the app does it.
            let _ = self.store.finish_turn(turn_id, Status::Interrupted).await;
        }
        open.then_some(turn)
    }

    /// Runs a turn to its end. It returns the next one, already open.
    async fn run(&self, turn: &Running, instance_id: Id) -> Option<Id> {
        let turn_id = turn.turn_id;
        let run = turn::run(self.clone(), turn_id, instance_id, turn.end.subscribe());
        // Also if it panics, the conversation has to stay usable.
        let outcome = tokio::spawn(run).await;
        let (status, refusal) = outcome.unwrap_or((Status::Failed, None));
        // In the conversation, a message that cannot be sent would block all that comes later.
        if let Ok(Some(message)) = self.store.next_waiting(instance_id).await
            && let Err(
                SendError::ContextTooLarge
                | SendError::ModelNotAvailable
                | SendError::ProviderNotAllowed,
            ) = self.check_fits(&message).await
        {
            let _ = self.store.hold_waiting(instance_id).await;
        }
        // Before saving the end, because whoever reads it also asks for the reason.
        if let Some(refusal) = refusal {
            self.state()
                .refusals
                .insert(instance_id, (turn_id, refusal));
        }
        let save = || self.store.finish_turn(turn_id, status);
        // Without this, the conversation would accept nothing else.
        let next = loop {
            match turn::insist(save).await {
                Ok(ended) => break ended.next,
                Err(_) if self.state().closing => break None,
                Err(_) => tokio::time::sleep(SLOW_RETRY).await,
            }
        };
        let mut state = self.state();
        // Another turn can have started by now, and its news must be the last.
        let same = |other: &Running| other.end.same_channel(&turn.end);
        if state.running.get(&instance_id).is_some_and(same) {
            state.running.remove(&instance_id);
            self.turn_changed(instance_id, turn_id, status, refusal);
        }
        // The next one left the queue, or all are held.
        self.queue_changed(instance_id);
        // Its conversation can be waiting to be deleted.
        self.marked.notify_one();
        next
    }
}

/// What was already warned: day, limit and percent.
type Warned = Option<(String, Micros, u8)>;

impl Engine {
    fn turn_changed(&self, instance_id: Id, turn_id: Id, status: Status, refusal: Option<Refusal>) {
        self.updates.publish(Update::TurnChanged {
            instance_id,
            turn_id,
            status,
            refusal,
        });
    }

    /// Warns once at 80% and once at 100% of the limit of the day. `least` is what is already
    /// known, because a call that does not fit also reaches the limit.
    async fn warn_of_day(&self, least: u8) {
        let Ok(day) = self.store.day_spending(store::now()).await else {
            return;
        };
        let Some(limit) = day.limit else {
            return;
        };
        let used = i128::from(day.used.get()) * 100;
        let reached = |percent: u8| used >= i128::from(limit.get()) * i128::from(percent);
        let percent = match () {
            () if least == 100 || reached(100) => 100,
            () if reached(80) => 80,
            () => return,
        };
        let mut state = self.state();
        let before = match &state.warned {
            Some((date, old, percent)) if *date == day.date && *old == limit => *percent,
            _ => 0,
        };
        if percent > before {
            state.warned = Some((day.date, limit, percent));
            let scope = Scope::DayCost;
            self.updates
                .publish(Update::BudgetWarning { scope, percent });
        }
    }
}

/// Runs to the end, also if nobody waits for it any more.
async fn whole<T: Send + 'static>(
    work: impl Future<Output = Result<T, SendError>> + Send + 'static,
) -> Result<T, SendError> {
    let result = tokio::spawn(work).await;
    result.unwrap_or(Err(StoreError::Panicked.into()))
}
