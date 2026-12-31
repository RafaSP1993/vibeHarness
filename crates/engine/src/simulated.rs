//! A model without network or cost, for the tests and the demo.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use domain::{CallError, Event, PartKind, Replay, StopReason, Usage};
use providers::{Answer, CallInput, Provider, Sent, Stream};
use tokio::time::{Instant, sleep_until};

#[derive(Clone, Debug)]
pub enum Step {
    Wait(Duration),
    Send(Event),
    Fail(CallError),
}

/// What it answers to a call.
type Answers = fn(&CallInput) -> Vec<Step>;

/// Plays each script once. Without any left, it answers in the same way to every message.
pub struct Simulated {
    id: &'static str,
    format: &'static str,
    scripts: Mutex<VecDeque<Vec<Step>>>,
    answers: Answers,
    received: Mutex<Vec<CallInput>>,
}

/// Repeats the message of the user.
impl Default for Simulated {
    fn default() -> Self {
        Self::new([])
    }
}

impl Simulated {
    pub fn new(scripts: impl IntoIterator<Item = Vec<Step>>) -> Self {
        Self {
            id: "mistral",
            format: "simulated.v1",
            scripts: Mutex::new(scripts.into_iter().collect()),
            answers: |input| {
                let text = format!("Respuesta de prueba a: {}", question(input));
                reply(&text, Duration::from_millis(60))
            },
            received: Mutex::default(),
        }
    }

    pub fn answering(answers: Answers) -> Self {
        Self {
            answers,
            ..Self::default()
        }
    }

    /// In the place of a provider, with its own format.
    pub fn named(id: &'static str, format: &'static str) -> Self {
        Self {
            id,
            format,
            ..Self::default()
        }
    }

    /// Adds a script after the others.
    pub fn next(&self, script: Vec<Step>) {
        lock(&self.scripts).push_back(script);
    }

    /// The calls until now.
    pub fn received(&self) -> Vec<CallInput> {
        lock(&self.received).clone()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Provider for Simulated {
    fn id(&self) -> &'static str {
        self.id
    }

    fn format(&self) -> &'static str {
        self.format
    }

    fn call(&self, input: CallInput) -> Answer<'_, Box<dyn Stream>> {
        let script = lock(&self.scripts).pop_front();
        let script = script.unwrap_or_else(|| (self.answers)(&input));
        lock(&self.received).push(input);
        Box::pin(async move {
            let mut steps = VecDeque::from(script);
            // A failure at the start is a refusal, without any stream.
            while let Some(Step::Wait(time)) = steps.front() {
                tokio::time::sleep(*time).await;
                steps.pop_front();
            }
            if let Some(Step::Fail(error)) = steps.front() {
                return Err(error.clone());
            }
            let stream: Box<dyn Stream> = Box::new(Script {
                format: self.format,
                steps,
                text: String::new(),
                until: None,
            });
            Ok(stream)
        })
    }
}

struct Script {
    format: &'static str,
    steps: VecDeque<Step>,
    text: String,
    /// End of the wait in the front.
    until: Option<Instant>,
}

impl Stream for Script {
    fn next(&mut self) -> Answer<'_, Option<Event>> {
        Box::pin(async move {
            loop {
                match self.steps.front().cloned() {
                    None => return Ok(None),
                    Some(Step::Fail(error)) => return Err(error),
                    Some(Step::Wait(time)) => {
                        let end = self.until.get_or_insert_with(|| Instant::now() + time);
                        sleep_until(*end).await;
                        self.until = None;
                        self.steps.pop_front();
                    }
                    Some(Step::Send(event)) => {
                        self.steps.pop_front();
                        if let Event::PartDelta { text, .. } = &event {
                            self.text += text;
                        }
                        return Ok(Some(event));
                    }
                }
            }
        })
    }

    fn replay(self: Box<Self>) -> Result<Replay, CallError> {
        Ok(Replay {
            format: self.format.into(),
            body: self.text.into_bytes(),
        })
    }
}

/// A finished reply with this text, in pieces of one word.
pub fn reply(text: &str, pause: Duration) -> Vec<Step> {
    let mut steps = vec![Step::Send(Event::PartStarted {
        position: 0,
        kind: PartKind::Text,
    })];
    for word in text.split_inclusive(' ') {
        steps.push(Step::Wait(pause));
        steps.push(Step::Send(Event::PartDelta {
            position: 0,
            text: word.into(),
        }));
    }
    steps.push(Step::Send(Event::PartFinished { position: 0 }));
    steps.extend(end(StopReason::Completed));
    steps
}

/// The last events of a reply.
pub fn end(reason: StopReason) -> [Step; 2] {
    let usage = Usage {
        input_uncached: Some(100),
        cache_read: Some(0),
        cache_write: None,
        output: Some(50),
        reasoning: Some(0),
    };
    let original = "simulated".into();
    [
        Step::Send(Event::Usage(usage)),
        Step::Send(Event::Finished { reason, original }),
    ]
}

/// The last message of the user.
pub fn question(input: &CallInput) -> &str {
    let question = input.history.iter().rev().find_map(|sent| match sent {
        Sent::User(text) => Some(text.as_str()),
        _ => None,
    });
    question.unwrap_or_default()
}
