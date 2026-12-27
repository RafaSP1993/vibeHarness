//! Keeps one copy of the app running, with a named pipe that only one process can create.

use std::io;
use std::time::Duration;

use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};
use tokio::time::sleep;

const ACCESS_DENIED: i32 = 5;
const PIPE_BUSY: i32 = 231;
const CLOSED_BY_CLIENT: i32 = 232;

/// Held by the first copy. Other copies connect to ask for its window.
pub(crate) struct Listener(NamedPipeServer);

/// The pipe of this user. Pipes are shared by all the users of the computer.
pub(crate) fn pipe_name(identifier: &str) -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    format!(r"\\.\pipe\{identifier}.{user}")
}

/// Returns `None` when another copy runs, after asking it to show its window.
pub(crate) async fn claim(name: &str) -> io::Result<Option<Listener>> {
    todo!("{name}")
}

impl Listener {
    /// Calls `show` each time another copy starts.
    pub(crate) async fn listen(self, show: impl Fn()) {
        show();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::mpsc::unbounded_channel;
    use tokio::time::timeout;

    use super::*;

    fn name(test: &str) -> String {
        pipe_name(&format!("vibeharness-test-{}-{test}", std::process::id()))
    }

    #[tokio::test]
    async fn later_copies_show_the_first_one() {
        let name = name("show");
        let first = claim(&name).await.unwrap().expect("nobody else runs");
        let (sender, mut shown) = unbounded_channel();
        tokio::spawn(first.listen(move || sender.send(()).unwrap()));

        for _ in 0..3 {
            assert!(claim(&name).await.unwrap().is_none());
            let request = timeout(Duration::from_secs(5), shown.recv()).await;
            assert_eq!(request.expect("the first copy is asked"), Some(()));
        }
        assert!(shown.try_recv().is_err(), "one request per copy");
    }

    #[tokio::test]
    async fn copies_started_together_leave_only_one() {
        let name = name("together");
        let (a, b, c) = tokio::join!(claim(&name), claim(&name), claim(&name));
        let first = [a, b, c].map(|copy| copy.unwrap().is_some());
        assert_eq!(first.iter().filter(|first| **first).count(), 1);
    }

    #[tokio::test]
    async fn the_app_can_start_again_after_it_ends() {
        let name = name("again");
        drop(claim(&name).await.unwrap().expect("nobody else runs"));
        assert!(claim(&name).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn other_errors_are_reported() {
        assert!(claim("not a pipe").await.is_err());
    }
}
