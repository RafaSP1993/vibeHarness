//! What protects the app from outside: API keys now, and later the network and the files.

mod keys;
mod secret;

#[cfg(windows)]
pub use keys::WindowsKeys;
pub use keys::{KeyError, KeyStore, MemoryKeys};
pub use secret::{InvalidKey, Secret};
