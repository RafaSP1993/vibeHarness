//! What protects the app from outside: API keys and the network, and later the files.

mod keys;
mod network;
mod secret;

#[cfg(windows)]
pub use keys::WindowsKeys;
pub use keys::{KeyError, KeyStore, MemoryKeys};
pub use network::{
    Auth, Blocked, Exit, NetworkError, NetworkLimits, Purpose, Request, Response, check_url,
    is_public,
};
pub use secret::{InvalidKey, Secret};
