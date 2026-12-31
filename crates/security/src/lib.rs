//! What protects the app from outside: API keys, the network and the files.

mod backup_key;
mod files;
mod keys;
mod network;
mod secret;

pub use backup_key::{backup_key, save_backup_key};
pub use files::{FileError, Root};
#[cfg(windows)]
pub use keys::WindowsKeys;
pub use keys::{KeyError, KeyStore, MemoryKeys};
#[cfg(any(test, feature = "testing"))]
pub use network::testing;
pub use network::{
    Auth, Blocked, Exit, LocalPath, NetworkError, NetworkLimits, Purpose, Request, Response,
    check_url, is_public,
};
pub use reqwest::{Method, header};
pub use secret::{InvalidKey, Secret};
