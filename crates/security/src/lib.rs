//! What protects the app from outside: API keys, the network and the files.

mod files;
mod keys;
mod network;
mod secret;

pub use files::{FileError, Root};
#[cfg(windows)]
pub use keys::WindowsKeys;
pub use keys::{KeyError, KeyStore, MemoryKeys};
#[cfg(any(test, feature = "testing"))]
pub use network::testing;
pub use network::{
    Auth, Blocked, Exit, NetworkError, NetworkLimits, Purpose, Request, Response, check_url,
    is_public,
};
pub use reqwest::{Method, header};
pub use secret::{InvalidKey, Secret};
