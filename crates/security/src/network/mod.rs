//! The only way out to the network.

mod address;
mod exit;

pub use address::{Blocked, check_url, is_public};
pub use exit::{Auth, Exit, NetworkError, NetworkLimits, Purpose, Request, Response};
