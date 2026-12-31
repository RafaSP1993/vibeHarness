//! One turn: up to three calls, until one gives a reply.

use std::time::Duration;

use domain::{CallError, Charged, ErrorKind, Event, Id, Labels, Part, PartBody, StopReason, Usage};
use providers::{CallInput, Provider, Stream};
use store::{BudgetError, Call, CallEnd, Scope, StartError, Status, StoreError};
use tokio::sync::watch;
use tokio::time::{MissedTickBehavior, interval, sleep};

use crate::history::{self, Context, POLICY, Prompt};
use crate::updates::{Live, Refusal, Update};
use crate::{Engine, SendError};

/// Before the second call and before the third one.
const WAITS: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(4)];
/// The longest wait that a provider can ask for.
const LONGEST_WAIT: Duration = Duration::from_secs(60);
const SAVE_EVERY: Duration = Duration::from_secs(1);
/// So that many conversations at once do not overload the window.
const GROUP_EVERY: Duration = Duration::from_millis(40);

type End = watch::Receiver<Option<Status>>;

/// How a turn ended, and why if there was no call.
pub type Outcome = (Status, Option<Refusal>);

const NOT_SAVED: Outcome = (Status::Failed, Some(Refusal::Storage));

const NOT_ALLOWED: Outcome = (Status::Failed, Some(Refusal::ProviderNotAllowed));

pub async fn run(engine: Engine, turn_id: Id, instance_id: Id, mut end: End) -> Outcome {
    let (context, prompt) = match prepare(&engine, instance_id).await {
        Ok(ready) => ready,
        // As the size, a message that waited is only checked here.
        Err(SendError::ModelNotAvailable) => {
            return (Status::Failed, Some(Refusal::ModelNotAvailable));
        }
        Err(SendError::ProviderNotAllowed) => return NOT_ALLOWED,
        Err(_) => return NOT_SAVED,
    };
    // A message that waited is only checked here.
    if context.check(&prompt).is_err() {
        return (Status::Failed, Some(Refusal::ContextTooLarge));
    }
    let mut waits = WAITS.into_iter();
    loop {
        if let Some(status) = *end.borrow() {
            return (status, None);
        }
        let prices = &context.model.prices;
        let highest = prices.highest(prompt.tokens, context.model.max_output.into());
        let start = engine
            .store
            .start_call(turn_id, highest, context.setup, None, store::now());
        let call = match start.await {
            Ok(call) => call,
            Err(StartError::Budget(BudgetError::Exceeded { scope, limit, used })) => {
                if scope == Scope::DayCost {
                    engine.warn_of_day(100).await;
                }
                return (Status::Failed, Some(Refusal::Limit { scope, limit, used }));
            }
            Err(StartError::Budget(BudgetError::Store(_))) => return NOT_SAVED,
            // The user can take it out between two calls.
            Err(StartError::NotAllowed) => return NOT_ALLOWED,
        };
        let message_id = call.message_id;
        let mut live = Live::start(&engine.updates, instance_id, turn_id, message_id);
        let input = CallInput {
            call_id: call.id,
            instance_id,
            model: context.model.name.clone(),
            policy: POLICY.into(),
            instructions: context.instructions.clone(),
            history: prompt.sent.clone(),
            max_output: context.model.max_output,
            effort: context.model.effort.clone(),
        };
        let mut reply = Reply::new(prompt.labels);
        let result = receive(
            &engine,
            &call,
            &*context.provider,
            input,
            &mut reply,
            &mut live,
            &mut end,
        )
        .await;
        live.flush();
        let empty = reply.parts.is_empty();
        let (record, error) = reply.close(result);
        let mut status = record.status;
        let saved = insist(|| engine.store.finish_call(&call, &record)).await;
        if saved.is_err() && status == Status::Completed {
            // The end of the turn also ends the call. The user can ask for the reply again.
            status = Status::Failed;
        }
        let kind = error.as_ref().map(|error| error.kind);
        let wait = match error {
            Some(error) if empty && is_temporary(error.kind) => waits.next().map(|wait| {
                let asked = error.retry_after.unwrap_or(wait);
                asked.clamp(wait, LONGEST_WAIT)
            }),
            _ => None,
        };
        live.end(match kind {
            Some(kind) => Update::CallFailed {
                instance_id,
                turn_id,
                message_id,
                kind,
                retry_in: wait,
            },
            None => Update::CallFinished {
                instance_id,
                turn_id,
                message_id,
            },
        });
        engine.warn_of_day(0).await;
        let Some(wait) = wait else {
            return (status, None);
        };
        tokio::select! {
            () = sleep(wait) => {}
            status = ordered(&mut end) => return (status, None),
        }
    }
}

async fn prepare(engine: &Engine, instance_id: Id) -> Result<(Context, Prompt), SendError> {
    let context = engine.context(instance_id, None).await?;
    let turns = history::to_answer(engine.store.history(instance_id).await?);
    let prompt = context.prompt(&turns);
    Ok((context, prompt))
}

/// Waits for an order to end.
async fn ordered(end: &mut End) -> Status {
    let order = end.wait_for(Option::is_some).await;
    order
        .ok()
        .and_then(|status| *status)
        .unwrap_or(Status::Interrupted)
}

fn is_temporary(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::RateLimit | ErrorKind::Overloaded | ErrorKind::Timeout | ErrorKind::Network
    )
}

/// Why nothing else arrives.
enum Ended {
    Finished,
    Ordered(Status, Charged),
    Failed(CallError),
}

/// Reads a reply to its end, saving it once per second.
async fn receive(
    engine: &Engine,
    call: &Call,
    provider: &dyn Provider,
    input: CallInput,
    reply: &mut Reply,
    live: &mut Live,
    end: &mut End,
) -> Ended {
    if let Some(status) = *end.borrow() {
        return Ended::Ordered(status, Charged::No);
    }
    let mut stream = tokio::select! {
        biased;
        status = ordered(end) => return Ended::Ordered(status, Charged::Unknown),
        stream = provider.call(input) => match stream {
            Ok(stream) => stream,
            Err(error) => return Ended::Failed(error),
        },
    };
    let mut save = interval(SAVE_EVERY);
    save.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut group = interval(GROUP_EVERY);
    group.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            biased;
            status = ordered(end) => return Ended::Ordered(status, Charged::Unknown),
            _ = save.tick() => {
                if reply.changed {
                    // The window must never have less than what is saved.
                    live.flush();
                    // The next one, or the end, saves what this one could not.
                    let saved = engine.store.save_reply(call, reply.parts()).await;
                    reply.changed = saved.is_err();
                }
            }
            _ = group.tick(), if live.is_pending() => live.flush(),
            event = stream.next() => match event {
                Ok(Some(event)) => {
                    live.add(&event);
                    reply.add(event);
                }
                Ok(None) => return finish(stream, reply),
                Err(error) => return Ended::Failed(error),
            },
        }
    }
}

fn finish(stream: Box<dyn Stream>, reply: &mut Reply) -> Ended {
    match stream.replay() {
        Ok(replay) => {
            reply.replay = Some(replay);
            Ended::Finished
        }
        Err(error) => Ended::Failed(error),
    }
}

/// What arrived of a reply.
struct Reply {
    labels: Labels,
    parts: Vec<PartBody>,
    usage: Option<Usage>,
    reason: Option<(StopReason, String)>,
    replay: Option<domain::Replay>,
    first_token_at: Option<store::Millis>,
    changed: bool,
}

impl Reply {
    fn new(labels: Labels) -> Self {
        Self {
            labels,
            parts: Vec::new(),
            usage: None,
            reason: None,
            replay: None,
            first_token_at: None,
            changed: false,
        }
    }

    fn add(&mut self, event: Event) {
        match event {
            Event::PartStarted { kind, .. } => {
                self.parts.push(PartBody::empty(kind));
                self.first_token_at.get_or_insert_with(store::now);
                self.changed = true;
            }
            Event::PartDelta { text, .. } => {
                if let Some(body) = self.parts.last_mut() {
                    body.push_str(&text);
                    self.changed = true;
                }
            }
            Event::PartFinished { .. } => {}
            Event::Usage(usage) => self.usage = Some(usage),
            Event::Finished { reason, original } => self.reason = Some((reason, original)),
        }
    }

    fn parts(&self) -> Vec<Part> {
        let part = |body: &PartBody| Part::from_model(body.clone(), self.labels);
        self.parts.iter().map(part).collect()
    }

    fn close(self, ended: Ended) -> (CallEnd, Option<CallError>) {
        let reason = self.reason.as_ref().map(|(reason, _)| *reason);
        let mut charged = Charged::Unknown;
        let (status, error) = match ended {
            Ended::Ordered(status, cost) => {
                charged = cost;
                (status, None)
            }
            Ended::Failed(error) => {
                charged = error.charged;
                (Status::Failed, Some(error))
            }
            Ended::Finished => match reason {
                Some(
                    StopReason::Completed
                    | StopReason::MaxOutput
                    | StopReason::ContextFull
                    | StopReason::Refused,
                ) => (Status::Completed, None),
                // Something new is never a success, and we offer no tools.
                _ => (Status::Failed, None),
            },
        };
        let end = CallEnd {
            parts: self.parts(),
            usage: self.usage,
            status,
            stop_reason: reason,
            original_reason: self.reason.map(|(_, original)| original),
            error: error.as_ref().map(|error| error.kind),
            charged,
            replay: self.replay,
            first_token_at: self.first_token_at,
            finished_at: store::now(),
        };
        (end, error)
    }
}

/// Tries to save several times: the disk can be busy or full for a moment.
pub async fn insist<T, F>(save: impl Fn() -> F) -> Result<T, StoreError>
where
    F: Future<Output = Result<T, StoreError>>,
{
    let mut wait = Duration::from_millis(100);
    loop {
        match save().await {
            Err(_) if wait < Duration::from_secs(4) => sleep(wait).await,
            result => return result,
        }
        wait *= 2;
    }
}
