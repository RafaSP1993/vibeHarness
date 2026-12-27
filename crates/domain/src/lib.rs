//! Security rules of the app. Pure code: no files, network or clock, except to create an `Id`.

mod action;
mod hash;
mod host;
mod id;
mod labels;
mod permissions;

pub use action::{Action, ActionHash, Effect, InvalidHash};
pub use hash::hash_fields;
pub use host::{Host, InvalidHost};
pub use id::{Id, InvalidId};
pub use labels::Labels;
pub use permissions::{Decision, Mode, Reason, Rules, decide};
