/// Money in millionths of a US dollar. Never negative.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Micros(i64);

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("an amount of money cannot be negative")]
pub struct NegativeAmount;

impl Micros {
    pub const ZERO: Micros = Micros(0);
    pub const MAX: Micros = Micros(i64::MAX);

    pub const fn new(value: i64) -> Result<Self, NegativeAmount> {
        if value < 0 {
            Err(NegativeAmount)
        } else {
            Ok(Self(value))
        }
    }

    pub const fn get(self) -> i64 {
        self.0
    }

    /// Adds without overflow: stops at `MAX`.
    #[must_use]
    pub const fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_amounts_are_refused() {
        assert_eq!(Micros::new(-1), Err(NegativeAmount));
        assert_eq!(Micros::new(0), Ok(Micros::ZERO));
    }

    #[test]
    fn sums_stop_at_the_highest_amount() {
        let one = Micros::new(1).unwrap();
        assert_eq!(one.saturating_add(one).get(), 2);
        assert_eq!(Micros::MAX.saturating_add(one), Micros::MAX);
    }
}
