use std::fmt;
use std::str::FromStr;

use uuid::Uuid;

/// Identifier of anything stored: a UUIDv7, so newer ones sort later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(Uuid);

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a valid identifier")]
pub struct InvalidId;

impl Id {
    /// Creates a new identifier from the current time.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl fmt::Display for Id {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.hyphenated().fmt(formatter)
    }
}

impl FromStr for Id {
    type Err = InvalidId;

    /// Accepts only the exact text that `Display` writes.
    fn from_str(text: &str) -> Result<Self, InvalidId> {
        let id = Uuid::try_parse(text).map(Self).map_err(|_| InvalidId)?;
        if id.0.get_version_num() == 7 && id.to_string() == text {
            Ok(id)
        } else {
            Err(InvalidId)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_survives_its_text() {
        let id = Id::new();
        assert_eq!(id.to_string().parse(), Ok(id));
    }

    #[test]
    fn newer_ids_sort_later() {
        let ids: Vec<Id> = (0..100).map(|_| Id::new()).collect();
        assert!(ids.is_sorted());
    }

    #[test]
    fn other_texts_are_refused() {
        let id = Id::new().to_string();
        let refused = [
            String::new(),
            "1".into(),
            id.to_uppercase(),
            id.replace('-', ""),
            format!("{{{id}}}"),
            "f47ac10b-58cc-4372-a567-0e02b2c3d479".into(), // version 4
        ];
        for text in refused {
            assert_eq!(text.parse::<Id>(), Err(InvalidId), "{text}");
        }
    }
}
