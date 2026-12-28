//! Keeps one copy of the app running, with a named pipe that only one process can create.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};
use tokio::sync::Notify;
use tokio::time::sleep;

/// A new copy waits 12 seconds for a busy one: more than an app needs to close.
const ATTEMPTS: u32 = 120;
const PAUSE: Duration = Duration::from_millis(100);

// Windows error codes.
const NOT_FOUND: i32 = 2;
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
    for _ in 0..ATTEMPTS {
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .max_instances(1)
            .access_outbound(false)
            .create(name);
        match server {
            Ok(server) => return Ok(Some(Listener(server))),
            Err(error) if is(&error, &[ACCESS_DENIED, PIPE_BUSY]) => {}
            Err(error) => return Err(error),
        }
        match ClientOptions::new().read(false).open(name) {
            Ok(_) => return Ok(None),
            // The other copy is with another request or closing, or has just ended.
            Err(error) if is(&error, &[PIPE_BUSY, NOT_FOUND]) => sleep(PAUSE).await,
            Err(error) => return Err(error),
        }
    }
    let message = "another copy is open and does not answer";
    Err(io::Error::new(io::ErrorKind::TimedOut, message))
}

impl Listener {
    /// Calls `show` each time another copy starts. After `closing`, new copies wait for this
    /// process to end and then take its place.
    pub(crate) async fn listen(self, closing: Arc<Notify>, show: impl Fn()) {
        loop {
            crate::log::write(crate::log::Level::Info, "waiting", &[]);
            let copy = tokio::select! {
                biased;
                () = closing.notified() => break,
                copy = self.0.connect() => copy,
            };
            let code = match &copy {
                Ok(()) => 0,
                Err(error) => i64::from(error.raw_os_error().unwrap_or(-1)),
            };
            crate::log::write(crate::log::Level::Info, "woken", &[("code", crate::log::Value::Number(code))]);
            match copy {
                Ok(()) => show(),
                Err(error) if is(&error, &[CLOSED_BY_CLIENT]) => show(),
                Err(_) => sleep(PAUSE).await,
            }
            crate::log::write(
                crate::log::Level::Info,
                "another_copy",
                &[("code", crate::log::Value::Number(code))],
            );
            // Leaves the pipe free for the next copy. It fails if the client has already left.
            let _ = self.0.disconnect();
        }
        let _ = self.0.disconnect();
        // Keeps the pipe, so that nobody else starts yet.
        std::future::pending().await
    }
}

fn is(error: &io::Error, codes: &[i32]) -> bool {
    error
        .raw_os_error()
        .is_some_and(|code| codes.contains(&code))
}

#[cfg(test)]
mod tests {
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
        tokio::spawn(first.listen(Arc::default(), move || sender.send(()).unwrap()));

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
        let start = || async {
            let first = claim(&name).await.unwrap();
            first.map(|first| tokio::spawn(first.listen(Arc::default(), || {})))
        };
        let (a, b, c) = tokio::join!(start(), start(), start());
        assert_eq!([a, b, c].iter().flatten().count(), 1);
    }

    #[tokio::test]
    async fn a_copy_started_while_the_first_closes_replaces_it() {
        let name = name("closing");
        let first = claim(&name).await.unwrap().expect("nobody else runs");
        let closing = Arc::new(Notify::new());
        let listener = tokio::spawn(first.listen(closing.clone(), || panic!("it is closing")));
        closing.notify_one();
        sleep(PAUSE).await;

        let next = tokio::spawn(async move { claim(&name).await });
        sleep(PAUSE * 3).await;
        assert!(!next.is_finished(), "it waits for the first copy to end");
        listener.abort();
        let next = timeout(Duration::from_secs(5), next).await.unwrap();
        assert!(next.unwrap().unwrap().is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn a_copy_that_gets_no_answer_reports_it() {
        let name = name("busy");
        let _first = claim(&name).await.unwrap().expect("nobody else runs");
        let _second = ClientOptions::new().read(false).open(&name).unwrap();
        let error = claim(&name).await.err().expect("nobody answers");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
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
