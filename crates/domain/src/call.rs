use std::fmt;
use std::time::Duration;

use crate::{Micros, PartKind};

/// What happens during a call to a model, the same for every provider.
#[derive(Clone, PartialEq, Eq)]
pub enum Event {
    PartStarted {
        position: u32,
        kind: PartKind,
    },
    PartDelta {
        position: u32,
        text: String,
    },
    PartFinished {
        position: u32,
    },
    /// Replaces an earlier one.
    Usage(Usage),
    /// `original` is the reason in the words of the provider.
    Finished {
        reason: StopReason,
        original: String,
    },
}

/// Without the text, which may be private.
impl fmt::Debug for Event {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PartStarted { position, .. } => write!(formatter, "PartStarted({position})"),
            Self::PartDelta { position, text } => {
                write!(formatter, "PartDelta({position}, {} bytes)", text.len())
            }
            Self::PartFinished { position } => write!(formatter, "PartFinished({position})"),
            Self::Usage(usage) => usage.fmt(formatter),
            Self::Finished { reason, .. } => write!(formatter, "Finished({reason:?})"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    Completed,
    ToolCalls,
    MaxOutput,
    ContextFull,
    Refused,
    Cancelled,
    Error,
    /// A new one. It never counts as a success.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    RateLimit,
    Overloaded,
    Timeout,
    Network,
    ContextTooLong,
    Auth,
    Billing,
    InvalidRequest,
    ContentPolicy,
}

/// Without the message of the provider, which may repeat private text.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the call to the model failed: {kind:?}")]
pub struct CallError {
    pub kind: ErrorKind,
    pub code: Option<String>,
    pub retry_after: Option<Duration>,
    pub charged: Charged,
}

/// Whether a call that failed may cost money.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charged {
    No,
    Unknown,
}

/// Tokens of a call. `None` is what the provider did not say, which is not zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_uncached: Option<u64>,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
    /// With the reasoning.
    pub output: Option<u64>,
    pub reasoning: Option<u64>,
}

/// What goes back to the provider in the next calls.
#[derive(Clone, PartialEq, Eq)]
pub struct Replay {
    pub format: String,
    pub body: Vec<u8>,
}

/// Without the body, which holds the text of the reply.
impl fmt::Debug for Replay {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "Replay({}, {} bytes)",
            self.format,
            self.body.len()
        )
    }
}

/// Price of a million tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prices {
    pub input: Micros,
    pub cached: Micros,
    pub output: Micros,
}

impl Prices {
    /// `None` if the provider did not say enough.
    pub fn cost(&self, usage: &Usage) -> Option<Micros> {
        Some(total(&[
            (usage.input_uncached?, self.input),
            (usage.cache_write.unwrap_or(0), self.input),
            (usage.cache_read.unwrap_or(0), self.cached),
            (usage.output?, self.output),
        ]))
    }

    /// The most that a call can cost, before it starts.
    pub fn highest(&self, input_tokens: u64, max_output: u64) -> Micros {
        total(&[(input_tokens, self.input), (max_output, self.output)])
    }
}

/// Adds up and rounds up once, at the end.
fn total(items: &[(u64, Micros)]) -> Micros {
    let sum = items.iter().fold(0_i128, |sum, (tokens, price)| {
        let item = i128::from(*tokens).saturating_mul(price.get().into());
        sum.saturating_add(item)
    });
    let rounded = sum.saturating_add(999_999) / 1_000_000;
    i64::try_from(rounded).map_or(Micros::MAX, |value| {
        Micros::new(value).unwrap_or(Micros::MAX)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prices(input: i64, cached: i64, output: i64) -> Prices {
        let micros = |value| Micros::new(value).unwrap();
        Prices {
            input: micros(input),
            cached: micros(cached),
            output: micros(output),
        }
    }

    fn usage(input: u64, cached: u64, output: u64) -> Usage {
        Usage {
            input_uncached: Some(input),
            cache_read: Some(cached),
            output: Some(output),
            ..Usage::default()
        }
    }

    fn cost(prices: Prices, usage: Usage) -> Option<i64> {
        prices.cost(&usage).map(Micros::get)
    }

    #[test]
    fn cost_of_a_known_call() {
        let large = prices(700_000, 70_000, 2_100_000);
        assert_eq!(cost(large, usage(1_000, 4_000, 500)), Some(2_030));
        assert_eq!(large.highest(5_000, 500).get(), 3_500 + 1_050);
        let mut written = usage(1_000, 0, 0);
        written.cache_write = Some(1_000);
        assert_eq!(cost(large, written), Some(1_400));
    }

    #[test]
    fn cost_rounds_up() {
        let small = prices(150_000, 15_000, 600_000);
        assert_eq!(cost(small, usage(0, 0, 0)), Some(0));
        assert_eq!(cost(small, usage(1, 0, 0)), Some(1));
        // Once, at the end: 0.15 + 0.015 + 0.6.
        assert_eq!(cost(small, usage(1, 1, 1)), Some(1));
        assert_eq!(small.highest(1, 0).get(), 1);
    }

    #[test]
    fn reasoning_is_not_charged_twice() {
        let large = prices(0, 0, 1_000_000);
        let mut thinking = usage(0, 0, 100);
        thinking.reasoning = Some(90);
        assert_eq!(cost(large, thinking), Some(100));
    }

    #[test]
    fn unknown_usage_has_no_cost() {
        let large = prices(700_000, 70_000, 2_100_000);
        assert_eq!(cost(large, Usage::default()), None);
        for missing in [
            Usage {
                input_uncached: None,
                ..usage(1, 1, 1)
            },
            Usage {
                output: None,
                ..usage(1, 1, 1)
            },
        ] {
            assert_eq!(cost(large, missing), None);
        }
        let without_cache = Usage {
            cache_read: None,
            ..usage(1_000, 0, 0)
        };
        assert_eq!(cost(large, without_cache), Some(700));
    }

    #[test]
    fn huge_numbers_do_not_overflow() {
        let max = i64::MAX;
        let huge = prices(max, max, max);
        let all = usage(u64::MAX, u64::MAX, u64::MAX);
        assert_eq!(cost(huge, all), Some(max));
        assert_eq!(huge.highest(u64::MAX, u64::MAX), Micros::MAX);
    }

    #[test]
    fn an_event_does_not_print_its_text() {
        let event = Event::PartDelta {
            position: 3,
            text: "SECRET".into(),
        };
        let printed = format!("{event:?}");
        assert!(printed.contains('3') && !printed.contains("SECRET"));
    }
}
