use domain::{CallError, ErrorKind, Event, PartKind, Replay, StopReason, Usage};
use serde_json::{Map, Value};

use super::{FORMAT, IN_CLOUD, PROVIDER, is_remote};
use crate::http::{Decode, failed, shorten};
use crate::lines::LineReader;

/// Turns the stream of a reply into events, and gathers its text.
#[derive(Default)]
pub struct Decoder {
    reader: LineReader,
    /// The part that is being written.
    open: Option<PartKind>,
    position: u32,
    text: String,
    done: bool,
}

impl Decode for Decoder {
    fn push(&mut self, bytes: &[u8], events: &mut Vec<Event>) -> Result<(), CallError> {
        let read = self.reader.push(bytes);
        for line in read.map_err(|_| failed(ErrorKind::Network))? {
            if self.done {
                break;
            }
            self.line(&line, events)?;
        }
        Ok(())
    }

    fn is_done(&self) -> bool {
        self.done
    }

    fn end(self) -> Result<Replay, CallError> {
        if !self.done {
            return Err(failed(ErrorKind::Network));
        }
        Ok(Replay {
            format: FORMAT.into(),
            body: self.text.into_bytes(),
        })
    }
}

impl Decoder {
    fn line(&mut self, line: &[u8], events: &mut Vec<Event>) -> Result<(), CallError> {
        let line: Map<String, Value> =
            serde_json::from_slice(line).map_err(|_| failed(ErrorKind::Network))?;
        let line = Value::Object(line);
        if !line["error"].is_null() {
            return Err(failed(ErrorKind::Overloaded));
        }
        if is_remote(&line) {
            return Err(CallError {
                code: Some(IN_CLOUD.into()),
                ..failed(ErrorKind::InvalidRequest)
            });
        }
        let message = &line["message"];
        for (field, kind) in [
            ("thinking", PartKind::Reasoning),
            ("content", PartKind::Text),
        ] {
            if let Some(text) = message[field].as_str().filter(|text| !text.is_empty()) {
                if kind == PartKind::Text {
                    self.text.push_str(text);
                }
                self.write(kind, text, events);
            }
        }
        if message["tool_calls"]
            .as_array()
            .is_some_and(|calls| !calls.is_empty())
        {
            let kind = PartKind::Unknown {
                provider: PROVIDER.into(),
                kind: "tool_calls".into(),
            };
            self.write(kind, "", events);
        }
        if line["done"] == true {
            self.finish(&line, events);
        }
        Ok(())
    }

    fn write(&mut self, kind: PartKind, text: &str, events: &mut Vec<Event>) {
        if self.open.as_ref() != Some(&kind) {
            self.close(events);
            events.push(Event::PartStarted {
                position: self.position,
                kind: kind.clone(),
            });
            self.open = Some(kind);
        }
        if !text.is_empty() {
            events.push(Event::PartDelta {
                position: self.position,
                text: text.into(),
            });
        }
    }

    fn close(&mut self, events: &mut Vec<Event>) {
        if self.open.take().is_some() {
            events.push(Event::PartFinished {
                position: self.position,
            });
            self.position += 1;
        }
    }

    fn finish(&mut self, line: &Value, events: &mut Vec<Event>) {
        self.close(events);
        events.push(Event::Usage(read_usage(line)));
        let original = shorten(line["done_reason"].as_str().unwrap_or_default());
        let reason = match original.as_str() {
            "stop" => StopReason::Completed,
            "length" => StopReason::MaxOutput,
            _ => StopReason::Other,
        };
        events.push(Event::Finished { reason, original });
        self.done = true;
    }
}

fn read_usage(line: &Value) -> Usage {
    let all = line["prompt_eval_count"].as_u64();
    let cached = line["prompt_eval_cached_count"].as_u64();
    let uncached = all.and_then(|all| all.checked_sub(cached.unwrap_or(0)));
    Usage {
        input_uncached: uncached,
        cache_read: cached.filter(|_| uncached.is_some()),
        cache_write: None,
        output: line["eval_count"].as_u64(),
        reasoning: None,
    }
}

#[cfg(test)]
mod tests {
    use domain::Charged;

    use super::*;

    const TEXT: &[u8] = include_bytes!("../fixtures/ollama/text.txt");
    const REASONING: &[u8] = include_bytes!("../fixtures/ollama/reasoning.txt");
    const CUT: &[u8] = include_bytes!("../fixtures/ollama/cut.txt");
    const ONLY_REASONING: &[u8] = include_bytes!("../fixtures/ollama/only-reasoning.txt");
    const MIDDLE: &[u8] = include_bytes!("../fixtures/ollama/error-middle.txt");

    type Decoded = Result<(Vec<Event>, Replay), CallError>;

    fn decode<'a>(pieces: impl IntoIterator<Item = &'a [u8]>) -> Decoded {
        let mut decoder = Decoder::default();
        let mut events = Vec::new();
        for piece in pieces {
            decoder.push(piece, &mut events)?;
        }
        Ok((events, decoder.end()?))
    }

    /// Joins the pieces of each part.
    fn parts(events: &[Event]) -> Vec<(PartKind, String)> {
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

    fn reason(events: &[Event]) -> (StopReason, &str) {
        match events.last() {
            Some(Event::Finished { reason, original }) => (*reason, original),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn any_split_gives_the_same_events() {
        for recording in [CUT, ONLY_REASONING] {
            let whole = decode([recording]).unwrap();
            for cut in 0..recording.len() {
                let (left, right) = recording.split_at(cut);
                assert_eq!(decode([left, right]).unwrap(), whole, "{cut}");
            }
        }
        for recording in [TEXT, REASONING] {
            let whole = decode([recording]).unwrap();
            assert_eq!(decode(recording.chunks(1)).unwrap(), whole);
        }
    }

    #[test]
    fn only_the_text_goes_back() {
        for (recording, end) in [(TEXT, "Núñez."), (REASONING, "")] {
            let (events, replay) = decode([recording]).unwrap();
            let parts = parts(&events);
            assert_eq!((parts.len(), &parts[0].0), (2, &PartKind::Reasoning));
            assert_eq!(parts[1].0, PartKind::Text);
            assert!(parts[1].1.ends_with(end), "{}", parts[1].1);
            assert_eq!(reason(&events), (StopReason::Completed, "stop"));
            assert_eq!(replay.format, "ollama.chat.v1");
            assert_eq!(replay.body, parts[1].1.as_bytes());
        }
    }

    #[test]
    fn a_reply_can_be_cut_by_its_limit() {
        for recording in [CUT, ONLY_REASONING] {
            let (events, replay) = decode([recording]).unwrap();
            assert_eq!(reason(&events), (StopReason::MaxOutput, "length"));
            let parts = parts(&events);
            assert_eq!((parts.len(), &parts[0].0), (1, &PartKind::Reasoning));
            assert_eq!(replay.body, b"");
        }
    }

    #[test]
    fn the_reason_to_stop_is_translated() {
        for (original, expected) in [
            ("stop", StopReason::Completed),
            ("length", StopReason::MaxOutput),
            ("load", StopReason::Other),
            ("new", StopReason::Other),
        ] {
            let line = format!("{{\"done\":true,\"done_reason\":\"{original}\"}}\n");
            let (events, _) = decode([line.as_bytes()]).unwrap();
            assert_eq!(reason(&events), (expected, original));
        }
        let (events, _) = decode([&b"{\"done\":true}\n"[..]]).unwrap();
        assert_eq!(reason(&events), (StopReason::Other, ""));
    }

    #[test]
    fn usage_separates_the_cached_tokens() {
        let usage = |recording| {
            let (events, _) = decode([recording]).unwrap();
            let found = events.iter().find_map(|event| match event {
                Event::Usage(usage) => Some((usage.input_uncached, usage.cache_read, usage.output)),
                _ => None,
            });
            found.unwrap()
        };
        assert_eq!(usage(TEXT), (Some(57), Some(0), Some(99)));
        assert_eq!(usage(CUT), (Some(17), Some(28), Some(12)));
        // Older versions do not say it.
        let old = b"{\"done\":true,\"prompt_eval_count\":9,\"eval_count\":2}\n";
        assert_eq!(usage(old), (Some(9), None, Some(2)));
    }

    #[test]
    fn an_error_can_come_in_the_middle() {
        let mut decoder = Decoder::default();
        let mut events = Vec::new();
        let error = decoder.push(MIDDLE, &mut events).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Overloaded);
        assert_eq!((error.code, error.charged), (None, Charged::Unknown));
        assert!(events.len() > 3);
        assert!(decoder.end().is_err());
    }

    #[test]
    fn a_reply_from_the_cloud_is_cut() {
        for field in ["remote_host", "remote_model"] {
            let line = format!("{{\"{field}\":\"x\",\"message\":{{\"content\":\"Hi\"}}}}\n");
            let error = decode([line.as_bytes()]).unwrap_err();
            assert_eq!(error.kind, ErrorKind::InvalidRequest);
            assert_eq!(error.code.as_deref(), Some(IN_CLOUD));
        }
    }

    #[test]
    fn a_reply_without_its_end_is_an_error() {
        let whole = TEXT.len();
        for bytes in [&TEXT[..whole - 1], &TEXT[..700], b"", b"nothing\n", b"[]\n"] {
            assert_eq!(decode([bytes]).unwrap_err().kind, ErrorKind::Network);
        }
        // Nothing after it counts.
        let more = [TEXT, b"nothing\n"].concat();
        assert_eq!(decode([&more[..]]), decode([TEXT]));
    }

    #[test]
    fn something_new_is_shown() {
        let line = b"{\"message\":{\"content\":\"Hi\",\"tool_calls\":[{}]},\"done\":true}\n";
        let (events, replay) = decode([&line[..]]).unwrap();
        let kind = PartKind::Unknown {
            provider: "ollama".into(),
            kind: "tool_calls".into(),
        };
        let expected = [(PartKind::Text, "Hi".into()), (kind, String::new())];
        assert_eq!(parts(&events), expected);
        assert_eq!(replay.body, b"Hi");
    }
}
