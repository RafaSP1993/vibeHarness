//! Which providers are failing now. Only in memory: a restart tries them all.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use domain::ErrorKind;
use tokio::time::Instant;

const FAILURES: u32 = 5;
const PAUSE: Duration = Duration::from_secs(60);

/// Clones share the same news.
#[derive(Clone, Default)]
pub struct Health(Arc<Mutex<HashMap<&'static str, State>>>);

/// The ones in a row, and the end of the pause.
#[derive(Default)]
struct State {
    failures: u32,
    down_until: Option<Instant>,
}

impl Health {
    /// Only counts what says that the provider does not work.
    pub fn failed(&self, provider: &'static str, kind: ErrorKind) {
        if !matches!(
            kind,
            ErrorKind::Overloaded | ErrorKind::Timeout | ErrorKind::Network
        ) {
            return;
        }
        let mut providers = self.lock();
        let state = providers.entry(provider).or_default();
        match state.down_until {
            Some(until) if Instant::now() < until => return,
            Some(_) => *state = State::default(),
            None => {}
        }
        state.failures += 1;
        if state.failures == FAILURES {
            state.down_until = Some(Instant::now() + PAUSE);
        }
    }

    pub fn worked(&self, provider: &'static str) {
        self.lock().remove(provider);
    }

    pub fn is_down(&self, provider: &str) -> bool {
        let until = self.lock().get(provider).and_then(|state| state.down_until);
        until.is_some_and(|until| Instant::now() < until)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<&'static str, State>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
