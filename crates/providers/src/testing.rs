//! What the tests of the adapters share.

use domain::{CallError, Event, Id, PartKind, Replay, StopReason, Usage};
use security::NetworkLimits;
use security::testing::{KEEP_OPEN, limits};

use crate::http::Decode;
use crate::{CallInput, Sent, Stream};

pub type Decoded = Result<(Vec<Event>, Replay), CallError>;

pub fn decode<'a, D: Decode>(pieces: impl IntoIterator<Item = &'a [u8]>) -> Decoded {
    let mut decoder = D::default();
    let mut events = Vec::new();
    for piece in pieces {
        decoder.push(piece, &mut events)?;
    }
    Ok((events, decoder.end()?))
}

/// Joins the pieces of each part.
pub fn parts(events: &[Event]) -> Vec<(PartKind, String)> {
    let mut parts: Vec<(PartKind, String)> = Vec::new();
    let mut open = None;
    for event in events {
        match event {
            Event::PartStarted { position, kind } => {
                assert_eq!((open, *position as usize), (None, parts.len()));
                open = Some(*position);
                parts.push((kind.clone(), String::new()));
            }
            Event::PartDelta { position, text } => {
                assert_eq!(open, Some(*position));
                assert!(!text.is_empty());
                parts.last_mut().unwrap().1 += text;
            }
            Event::PartFinished { position } => assert_eq!(open.take(), Some(*position)),
            Event::Usage(_) => {}
            Event::Finished { .. } => assert_eq!(open, None),
        }
    }
    assert_eq!(open, None);
    parts
}

/// The last one, which counts everything.
pub fn usage(events: &[Event]) -> Usage {
    let usage = |event: &Event| match event {
        Event::Usage(usage) => Some(*usage),
        _ => None,
    };
    events.iter().rev().find_map(usage).unwrap()
}

pub fn reason(events: &[Event]) -> (StopReason, &str) {
    match events.last() {
        Some(Event::Finished { reason, original }) => (*reason, original),
        other => panic!("{other:?}"),
    }
}

pub fn input() -> CallInput {
    CallInput {
        call_id: Id::new(),
        instance_id: Id::new(),
        model: "mistral-small-2603".into(),
        policy: "Be brief.".into(),
        instructions: None,
        history: vec![Sent::User("Hola".into())],
        context_window: 128_000,
        max_output: 1_000,
        effort: None,
    }
}

pub fn wide() -> NetworkLimits {
    NetworkLimits {
        answer: 1_000_000,
        ..limits()
    }
}

/// An answer without a declared length, in several pieces.
pub fn stream(pieces: &[&str]) -> Vec<String> {
    let head = format!("HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n{KEEP_OPEN}\r\n\r\n");
    let chunk = |piece: &&str| format!("{:x}\r\n{piece}\r\n", piece.len());
    std::iter::once(head)
        .chain(pieces.iter().map(chunk))
        .collect()
}

pub fn answer(status: u16, headers: &str, body: &str) -> Vec<String> {
    let length = body.len();
    vec![format!(
        "HTTP/1.1 {status} X\r\ncontent-length: {length}\r\n{headers}connection: close\r\n\r\n{body}"
    )]
}

pub async fn read(stream: &mut dyn Stream) -> (Vec<Event>, Option<CallError>) {
    let mut events = Vec::new();
    loop {
        match stream.next().await {
            Ok(Some(event)) => events.push(event),
            Ok(None) => return (events, None),
            Err(error) => return (events, Some(error)),
        }
    }
}
