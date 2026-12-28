//! Encrypted copies. The format is fixed in `docs/plan/milestone-3.md`, task 1.

mod format;
mod recovery;

use std::{fmt, io};

use aws_lc_rs::rand;
use zeroize::Zeroizing;

pub use format::{is_of, open, seal};

const KEY: usize = 32;

/// Opens every copy of the user.
pub struct Key(Zeroizing<[u8; KEY]>);

impl Key {
    pub fn new() -> Result<Self, BackupError> {
        let mut bytes = Zeroizing::new([0; KEY]);
        random(&mut *bytes)?;
        Ok(Self(bytes))
    }

    /// The key as text, for the user to keep it.
    #[must_use]
    pub fn to_recovery(&self) -> Zeroizing<String> {
        recovery::write(&self.0)
    }

    /// Ignores spaces, hyphens and case.
    pub fn from_recovery(text: &str) -> Result<Self, BackupError> {
        recovery::read(text)
            .map(Self)
            .ok_or(BackupError::BadRecovery)
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(..)")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("the copy was made with another key")]
    WrongKey,
    #[error("the copy is damaged")]
    Damaged,
    #[error("the copy was made by a newer version")]
    NewerFormat,
    #[error("the recovery key is not correct")]
    BadRecovery,
    #[error("the encryption failed")]
    Encryption,
    #[error(transparent)]
    Io(#[from] io::Error),
}

fn random(bytes: &mut [u8]) -> Result<(), BackupError> {
    rand::fill(bytes).map_err(|_| BackupError::Encryption)
}
