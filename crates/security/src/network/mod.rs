//! The only way out to the network.

mod address;
mod exit;
mod local;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use address::{Blocked, check_url, is_public};
pub use exit::{Auth, Exit, NetworkError, NetworkLimits, Purpose, Request, Response};
pub use local::LocalPath;
