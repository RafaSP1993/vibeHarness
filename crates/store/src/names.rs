//! The text that the tables use for each value.

use domain::{Authority, ErrorKind, Origin, Role, StopReason};

use crate::{Status, StoreError};

pub(crate) trait Name: Copy + 'static {
    const ALL: &'static [(Self, &'static str)];

    fn name(self) -> &'static str;

    fn read(text: &str) -> Result<Self, StoreError> {
        let found = Self::ALL.iter().find(|(_, name)| *name == text);
        found.map(|(value, _)| *value).ok_or(StoreError::Invalid)
    }
}

macro_rules! names {
    ($type:ident { $($value:ident = $name:literal),+ $(,)? }) => {
        impl Name for $type {
            const ALL: &'static [(Self, &'static str)] = &[$((Self::$value, $name)),+];

            fn name(self) -> &'static str {
                match self { $(Self::$value => $name),+ }
            }
        }
    };
}

names!(Role {
    User = "user",
    Assistant = "assistant",
    Tool = "tool",
    Harness = "harness",
});
names!(Origin {
    User = "user",
    Model = "model",
    Tool = "tool",
    File = "file",
    Memory = "memory",
    Node = "node",
    Harness = "harness",
});
names!(Authority {
    Instruction = "instruction",
    Data = "data",
});
names!(Status {
    Running = "running",
    Completed = "completed",
    Failed = "failed",
    Stopped = "stopped",
    Interrupted = "interrupted",
});
names!(StopReason {
    Completed = "completed",
    ToolCalls = "tool_calls",
    MaxOutput = "max_output",
    ContextFull = "context_full",
    Refused = "refused",
    Cancelled = "cancelled",
    Error = "error",
    Other = "other",
});
names!(ErrorKind {
    RateLimit = "rate_limit",
    Overloaded = "overloaded",
    Timeout = "timeout",
    Network = "network",
    ContextTooLong = "context_too_long",
    Auth = "auth",
    Billing = "billing",
    InvalidRequest = "invalid_request",
    ContentPolicy = "content_policy",
});
