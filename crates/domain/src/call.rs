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
pub struct Rates {
    pub input: Micros,
    pub cached: Micros,
    pub cache_write: Micros,
    pub output: Micros,
}

/// The rates of a request with more than `over` tokens of input, cached included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Long {
    pub over: u64,
    pub rates: Rates,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prices {
    pub normal: Rates,
    pub long: Option<Long>,
}

impl Prices {
    /// `None` if the provider did not say enough.
    pub fn cost(&self, usage: &Usage) -> Option<Micros> {
        let input = usage.input_uncached?;
        let written = usage.cache_write.unwrap_or(0);
        let cached = usage.cache_read.unwrap_or(0);
        let rates = self
            .long(input.saturating_add(written).saturating_add(cached))
            .unwrap_or(self.normal);
        Some(total(&[
            (input, rates.input),
            (written, rates.cache_write),
            (cached, rates.cached),
            (usage.output?, rates.output),
        ]))
    }

    /// The most that a call can cost, before it starts. `input_tokens` is the most that it can
    /// send, so it can still end as a normal request.
    pub fn highest(&self, input_tokens: u64, max_output: u64) -> Micros {
        let highest = |rates: Rates| {
            let input = rates.input.max(rates.cache_write).max(rates.cached);
            total(&[(input_tokens, input), (max_output, rates.output)])
        };
        let long = self.long(input_tokens).map(highest);
        highest(self.normal).max(long.unwrap_or(Micros::ZERO))
    }

    fn long(&self, input_tokens: u64) -> Option<Rates> {
        let long = self.long.filter(|long| input_tokens > long.over)?;
        Some(long.rates)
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

    fn rates([input, cached, cache_write, output]: [i64; 4]) -> Rates {
        let micros = |value| Micros::new(value).unwrap();
        Rates {
            input: micros(input),
            cached: micros(cached),
            cache_write: micros(cache_write),
            output: micros(output),
        }
    }

    /// Writing the cache costs the same as the input.
    fn prices(input: i64, cached: i64, output: i64) -> Prices {
        Prices {
            normal: rates([input, cached, input, output]),
            long: None,
        }
    }

    fn with_long(normal: [i64; 4], over: u64, long: [i64; 4]) -> Prices {
        Prices {
            normal: rates(normal),
            long: Some(Long {
                over,
                rates: rates(long),
            }),
        }
    }

    fn haiku() -> Prices {
        let normal = [100_000, 10_000, 125_000, 500_000];
        with_long(normal, 100_000, [500_000, 50_000, 625_000, 2_500_000])
    }

    fn sol() -> Prices {
        let normal = [2_000_000, 100_000, 2_500_000, 10_000_000];
        let long = [4_000_000, 200_000, 5_000_000, 15_000_000];
        with_long(normal, 272_000, long)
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
    fn writing_the_cache_has_its_price() {
        let opus = Prices {
            normal: rates([4_000_000, 200_000, 5_000_000, 20_000_000]),
            long: None,
        };
        let mut written = usage(0, 0, 0);
        written.cache_write = Some(1_000);
        assert_eq!(cost(opus, written), Some(5_000));
        // All of it can be written.
        assert_eq!(opus.highest(1_000, 0).get(), 5_000);
    }

    #[test]
    fn a_long_request_pays_more_for_everything() {
        assert_eq!(cost(sol(), usage(272_000, 0, 1_000)), Some(554_000));
        assert_eq!(cost(sol(), usage(272_001, 0, 1_000)), Some(1_103_004));
    }

    #[test]
    fn cached_tokens_count_for_the_long_price() {
        // 20,000 at 0.50, 90,000 at 0.05.
        assert_eq!(cost(haiku(), usage(20_000, 90_000, 0)), Some(14_500));
        let mut written = usage(20_000, 0, 0);
        written.cache_write = Some(90_000);
        assert_eq!(cost(haiku(), written), Some(66_250));
    }

    #[test]
    fn the_highest_cost_is_never_below_the_real_one() {
        let cheaper_when_long = with_long([9, 9, 9, 9_000_000], 1_000, [8, 8, 8, 8]);
        for prices in [haiku(), sol(), cheaper_when_long] {
            let mut seed = 7_u64;
            let mut random = |most: u64| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                (seed >> 33) % (most + 1)
            };
            for _ in 0..10_000 {
                let mut real = usage(random(150_000), random(150_000), random(40_000));
                real.cache_write = Some(random(150_000));
                let input = real.input_uncached.unwrap()
                    + real.cache_read.unwrap()
                    + real.cache_write.unwrap();
                // What is counted before the call can be more than what is really sent.
                let highest = prices.highest(input + random(150_000), real.output.unwrap());
                assert!(
                    prices.cost(&real).unwrap() <= highest,
                    "{prices:?} {real:?}"
                );
            }
        }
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
