use domain::{CallError, Charged, ErrorKind, Event, PartKind, Replay, StopReason, Usage};
use serde_json::{Map, Value, json};

use super::errors::{known_kind, read_code};
use super::{FORMAT, MAX_NAME};
use crate::sse::SseReader;

/// Turns the stream of a reply into events, and gathers what must be sent back later.
#[derive(Default)]
pub struct Decoder {
    reader: SseReader,
    /// The part that is being written.
    open: Option<PartKind>,
    position: u32,
    content: Vec<Value>,
    reason: Option<String>,
    done: bool,
}

impl Decoder {
    /// Adds to `events` what these bytes say, also what comes before an error.
    pub fn push(&mut self, bytes: &[u8], events: &mut Vec<Event>) -> Result<(), CallError> {
        let read = self.reader.push(bytes);
        for data in read.map_err(|_| failed(ErrorKind::Network))? {
            if self.done {
                break;
            }
            if data == b"[DONE]" {
                self.finish(events)?;
            } else {
                self.chunk(&data, events)?;
            }
        }
        Ok(())
    }

    /// Whether nothing else is expected.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Call it when the connection closes. A reply that did not finish is an error.
    pub fn end(self) -> Result<Replay, CallError> {
        if !self.done {
            return Err(failed(ErrorKind::Network));
        }
        let content = match self.content.as_slice() {
            [] => json!(""),
            [only]
                if only.as_object().is_some_and(|fields| fields.len() == 2)
                    && only["type"] == "text" =>
            {
                only["text"].clone()
            }
            _ => Value::Array(self.content),
        };
        let message = json!({ "role": "assistant", "content": content });
        Ok(Replay {
            format: FORMAT.into(),
            body: message.to_string().into_bytes(),
        })
    }

    fn chunk(&mut self, data: &[u8], events: &mut Vec<Event>) -> Result<(), CallError> {
        let chunk: Map<String, Value> =
            serde_json::from_slice(data).map_err(|_| failed(ErrorKind::Network))?;
        let error = chunk.get("error").filter(|error| !error.is_null());
        if error.is_some() || chunk.get("object").is_some_and(|object| object == "error") {
            let code = error
                .map_or(chunk.get("code"), |error| error.get("code"))
                .and_then(read_code);
            let kind = code.as_deref().and_then(known_kind);
            return Err(CallError {
                code,
                ..failed(kind.unwrap_or(ErrorKind::Overloaded))
            });
        }
        // We only ask for one reply.
        if let Some(choice) = chunk.get("choices").and_then(|choices| choices.get(0)) {
            let delta = &choice["delta"];
            match &delta["content"] {
                Value::Null => {}
                Value::String(text) => self.add(json!({ "type": "text", "text": text }), events),
                Value::Array(items) => {
                    for item in items {
                        self.add(item.clone(), events);
                    }
                }
                other => self.add(other.clone(), events),
            }
            if delta["tool_calls"]
                .as_array()
                .is_some_and(|calls| !calls.is_empty())
            {
                self.write(unknown("tool_calls"), "", events);
            }
            if let Some(reason) = choice["finish_reason"].as_str() {
                self.reason = Some(shorten(reason));
            }
        }
        if let Some(usage) = chunk.get("usage").filter(|usage| usage.is_object()) {
            events.push(Event::Usage(read_usage(usage)));
        }
        Ok(())
    }

    /// Adds a piece of content, of any type.
    fn add(&mut self, item: Value, events: &mut Vec<Event>) {
        match (item["type"].as_str(), &item["text"], &item["thinking"]) {
            (Some("text"), Value::String(text), _) => self.write(PartKind::Text, text, events),
            (Some("thinking"), _, Value::Array(pieces)) => {
                for piece in pieces {
                    match (piece["type"].as_str(), piece["text"].as_str()) {
                        (Some("text"), Some(text)) => {
                            self.write(PartKind::Reasoning, text, events);
                        }
                        (kind, _) => self.write(unknown(kind.unwrap_or("?")), "", events),
                    }
                }
            }
            (kind, ..) => self.write(unknown(kind.unwrap_or("?")), "", events),
        }
        if let Some(item) = returnable(item) {
            join(&mut self.content, item);
        }
    }

    /// Continues the open part, or starts another one.
    fn write(&mut self, kind: PartKind, text: &str, events: &mut Vec<Event>) {
        let is_unknown = matches!(kind, PartKind::Unknown { .. });
        if text.is_empty() && !is_unknown {
            return;
        }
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

    fn finish(&mut self, events: &mut Vec<Event>) -> Result<(), CallError> {
        let original = self.reason.take().ok_or(failed(ErrorKind::Network))?;
        self.close(events);
        let reason = match original.as_str() {
            "stop" => StopReason::Completed,
            "length" => StopReason::MaxOutput,
            "model_length" => StopReason::ContextFull,
            "tool_calls" => StopReason::ToolCalls,
            "error" => StopReason::Error,
            _ => StopReason::Other,
        };
        events.push(Event::Finished { reason, original });
        self.done = true;
        Ok(())
    }
}

/// The reply had started, so it may cost money.
fn failed(kind: ErrorKind) -> CallError {
    CallError {
        kind,
        code: None,
        retry_after: None,
        charged: Charged::Unknown,
    }
}

fn unknown(kind: &str) -> PartKind {
    PartKind::Unknown {
        provider: "mistral".into(),
        kind: shorten(kind),
    }
}

fn shorten(name: &str) -> String {
    name[..name.floor_char_boundary(MAX_NAME)].into()
}

fn read_usage(usage: &Value) -> Usage {
    let all = usage["prompt_tokens"].as_u64();
    let cached = usage["prompt_tokens_details"]["cached_tokens"].as_u64();
    let uncached = all.and_then(|all| all.checked_sub(cached.unwrap_or(0)));
    Usage {
        input_uncached: uncached,
        cache_read: cached.filter(|_| uncached.is_some()),
        cache_write: None,
        output: usage["completion_tokens"].as_u64(),
        reasoning: usage["completion_tokens_details"]["reasoning_tokens"].as_u64(),
    }
}

/// What can be sent back of a piece. Mistral would refuse the whole conversation for the rest.
fn returnable(mut item: Value) -> Option<Value> {
    match item["type"].as_str()? {
        "text" => {}
        "thinking" => item["thinking"].as_array_mut()?.retain(is_text),
        _ => return None,
    }
    is_returnable(&item).then_some(item)
}

fn is_text(item: &Value) -> bool {
    item["type"] == "text" && item["text"].as_str().is_some_and(|text| !text.is_empty())
}

/// A piece of text, or a piece of reasoning that only has text.
pub fn is_returnable(item: &Value) -> bool {
    let thinking = item["thinking"].as_array();
    is_text(item)
        || item["type"] == "thinking"
            && thinking.is_some_and(|pieces| !pieces.is_empty() && pieces.iter().all(is_text))
}

/// Adds a piece to a list, or to its last piece if both are text or both are reasoning.
fn join(list: &mut Vec<Value>, item: Value) {
    let (Some(last), Value::Object(fields)) = (list.last_mut(), &item) else {
        list.push(item);
        return;
    };
    let joins = matches!(item["type"].as_str(), Some("text" | "thinking"));
    if !joins || last["type"] != item["type"] {
        list.push(item);
        return;
    }
    for (name, value) in fields {
        match (&mut last[name], value) {
            (Value::String(text), Value::String(more)) if name == "text" => text.push_str(more),
            (Value::Array(pieces), Value::Array(more)) if name == "thinking" => {
                for piece in more {
                    join(pieces, piece.clone());
                }
            }
            (field, value) => *field = value.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &[u8] = include_bytes!("../fixtures/mistral/text.txt");
    const REASONING: &[u8] = include_bytes!("../fixtures/mistral/reasoning.txt");
    const CUT: &[u8] = include_bytes!("../fixtures/mistral/cut.txt");
    const ONLY_REASONING: &[u8] = include_bytes!("../fixtures/mistral/only-reasoning.txt");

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

    fn usage(events: &[Event]) -> Usage {
        let usage = |event: &Event| match event {
            Event::Usage(usage) => Some(*usage),
            _ => None,
        };
        events.iter().find_map(usage).unwrap()
    }

    fn reason(events: &[Event]) -> (StopReason, &str) {
        match events.last() {
            Some(Event::Finished { reason, original }) => (*reason, original),
            other => panic!("{other:?}"),
        }
    }

    fn message(replay: &Replay) -> Value {
        serde_json::from_slice(&replay.body).unwrap()
    }

    /// A stream with these pieces of content.
    fn stream(contents: &[Value]) -> String {
        let mut text = String::new();
        for content in contents {
            let chunk = json!({ "choices": [{ "delta": { "content": content } }] });
            text += &format!("data: {chunk}\n\n");
        }
        text + &finish("stop")
    }

    fn finish(reason: &str) -> String {
        let chunk = json!({ "choices": [{ "delta": {}, "finish_reason": reason }] });
        format!("data: {chunk}\n\ndata: [DONE]\n\n")
    }

    fn error(text: &str) -> CallError {
        decode([text.as_bytes()]).unwrap_err()
    }

    #[test]
    fn any_split_gives_the_same_events() {
        for recording in [TEXT, CUT, ONLY_REASONING] {
            let whole = decode([recording]).unwrap();
            for cut in 0..recording.len() {
                let (left, right) = recording.split_at(cut);
                assert_eq!(decode([left, right]).unwrap(), whole, "{cut}");
            }
        }
        let whole = decode([REASONING]).unwrap();
        assert_eq!(decode(REASONING.chunks(1)).unwrap(), whole);
    }

    #[test]
    fn a_text_is_one_part() {
        let (events, replay) = decode([TEXT]).unwrap();
        let expected = "El café está listo ☕, señora Núñez.";
        assert_eq!(parts(&events), [(PartKind::Text, expected.into())]);
        assert_eq!(reason(&events), (StopReason::Completed, "stop"));
        assert_eq!(replay.format, "mistral.chat.v1");
        assert_eq!(
            message(&replay),
            json!({ "role": "assistant", "content": expected })
        );
    }

    #[test]
    fn reasoning_and_text_are_two_parts() {
        let (events, replay) = decode([REASONING]).unwrap();
        let parts = parts(&events);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].0, PartKind::Reasoning);
        assert!(parts[0].1.starts_with("El usuario pregunta \"Cuánto"));
        assert_eq!(parts[1].0, PartKind::Text);
        assert!(parts[1].1.ends_with("17 por 23 es 391."));
        // What goes back has the same, joined.
        let thinking = json!([{ "type": "text", "text": parts[0].1 }]);
        let content = json!([
            { "type": "thinking", "thinking": thinking },
            { "type": "text", "text": parts[1].1 },
        ]);
        assert_eq!(
            message(&replay),
            json!({ "role": "assistant", "content": content })
        );
    }

    #[test]
    fn a_reply_can_be_cut_by_its_limit() {
        let (events, _) = decode([CUT]).unwrap();
        assert_eq!(reason(&events), (StopReason::MaxOutput, "length"));
        assert_eq!(parts(&events)[0].0, PartKind::Text);
        let (events, _) = decode([ONLY_REASONING]).unwrap();
        assert_eq!(reason(&events), (StopReason::MaxOutput, "length"));
        let parts = parts(&events);
        assert_eq!((parts.len(), &parts[0].0), (1, &PartKind::Reasoning));
    }

    #[test]
    fn the_reason_to_stop_is_translated() {
        for (original, expected) in [
            ("stop", StopReason::Completed),
            ("length", StopReason::MaxOutput),
            ("model_length", StopReason::ContextFull),
            ("tool_calls", StopReason::ToolCalls),
            ("error", StopReason::Error),
            ("new", StopReason::Other),
        ] {
            let (events, _) = decode([finish(original).as_bytes()]).unwrap();
            assert_eq!(reason(&events), (expected, original));
        }
    }

    #[test]
    fn usage_separates_the_cached_tokens() {
        let (events, _) = decode([REASONING]).unwrap();
        assert_eq!(
            usage(&events),
            Usage {
                input_uncached: Some(32),
                cache_read: Some(0),
                cache_write: None,
                output: Some(166),
                reasoning: Some(155),
            }
        );
        let read = |value: Value| {
            let text = format!("data: {}\n\n{}", json!({ "usage": value }), finish("stop"));
            usage(&decode([text.as_bytes()]).unwrap().0)
        };
        let cached = |cached: u64| {
            let details = json!({ "cached_tokens": cached });
            read(
                json!({ "prompt_tokens": 100, "completion_tokens": 5, "prompt_tokens_details": details }),
            )
        };
        assert_eq!(
            (cached(60).input_uncached, cached(60).cache_read),
            (Some(40), Some(60))
        );
        // Impossible or missing numbers are unknown, not zero.
        assert_eq!(
            (cached(101).input_uncached, cached(101).cache_read),
            (None, None)
        );
        let without_details = read(json!({ "prompt_tokens": 100, "completion_tokens": -5 }));
        assert_eq!(without_details.input_uncached, Some(100));
        assert_eq!(
            (without_details.cache_read, without_details.output),
            (None, None)
        );
    }

    #[test]
    fn a_stream_without_end_is_not_a_success() {
        let done = TEXT.len() - "data: [DONE]\n\n".len();
        for text in [&TEXT[..done], &TEXT[..200], b"", b"data: [DONE]\n\n"] {
            let error = decode([text]).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Network);
            assert_eq!(error.charged, Charged::Unknown);
        }
    }

    #[test]
    fn nothing_counts_after_the_end() {
        let more = [TEXT, TEXT, b"data: {broken\n\n"].concat();
        assert_eq!(decode([more.as_slice()]), decode([TEXT]));
    }

    #[test]
    fn an_unknown_piece_is_kept_as_unknown() {
        let image = json!({ "type": "image_url", "image_url": "x" });
        let text = stream(&[json!("One"), json!([image]), json!("Two")]);
        let (events, replay) = decode([text.as_bytes()]).unwrap();
        let unknown = |kind: &str| PartKind::Unknown {
            provider: "mistral".into(),
            kind: kind.into(),
        };
        assert_eq!(
            parts(&events),
            [
                (PartKind::Text, "One".into()),
                (unknown("image_url"), String::new()),
                (PartKind::Text, "Two".into()),
            ]
        );
        // Mistral could refuse it in every later call.
        assert_eq!(message(&replay)["content"], "OneTwo");

        // Inside the reasoning, without a type, or with a name too long.
        let thinking = |inner| json!([{ "type": "thinking", "thinking": [inner] }]);
        let long = "é".repeat(1_000);
        for (content, kind) in [
            (thinking(json!({ "type": "reference" })), "reference"),
            (json!([7]), "?"),
            (json!({ "type": "x" }), "x"),
            (json!([{ "type": long }]), &long[..64]),
        ] {
            let text = stream(&[content]);
            let (events, _) = decode([text.as_bytes()]).unwrap();
            assert_eq!(parts(&events), [(unknown(kind), String::new())]);
        }
        // Nobody offered it tools.
        let call = json!({ "choices": [{ "delta": { "tool_calls": [{ "id": "x" }] } }] });
        let text = format!("data: {call}\n\n{}", finish("tool_calls"));
        let (events, _) = decode([text.as_bytes()]).unwrap();
        assert_eq!(parts(&events), [(unknown("tool_calls"), String::new())]);
    }

    #[test]
    fn a_strange_piece_does_not_spoil_the_record() {
        let thinking = |inner| json!([{ "type": "thinking", "thinking": inner }]);
        for piece in [
            json!([{ "type": "text", "text": 5 }]),
            json!([{ "type": "text" }]),
            json!([{}]),
            json!([7]),
            thinking(json!("x")),
            thinking(json!([])),
            thinking(json!([{ "type": "reference" }])),
        ] {
            let text = stream(&[json!("A"), piece.clone()]);
            let (_, replay) = decode([text.as_bytes()]).unwrap();
            let expected = json!({ "role": "assistant", "content": "A" });
            assert_eq!(message(&replay), expected, "{piece}");
        }
    }

    #[test]
    fn the_usage_does_not_split_the_text() {
        let chunk = |text: &str| {
            let choice = json!({ "delta": { "content": text } });
            let usage = json!({ "prompt_tokens": 1, "completion_tokens": 1 });
            format!(
                "data: {}\n\n",
                json!({ "choices": [choice], "usage": usage })
            )
        };
        let text = chunk("One") + &chunk("Two") + &finish("stop");
        let (events, _) = decode([text.as_bytes()]).unwrap();
        assert_eq!(parts(&events), [(PartKind::Text, "OneTwo".into())]);
    }

    #[test]
    fn a_signature_of_the_reasoning_is_kept() {
        let piece = |text: &str| json!([{ "type": "thinking", "thinking": [{ "type": "text", "text": text }] }]);
        let mut last = piece("two");
        last[0]["signature"] = json!("abc");
        let text = stream(&[piece("one "), last.clone()]);
        let (events, replay) = decode([text.as_bytes()]).unwrap();
        assert_eq!(parts(&events), [(PartKind::Reasoning, "one two".into())]);
        last[0]["thinking"][0]["text"] = json!("one two");
        assert_eq!(message(&replay)["content"], last);
    }

    #[test]
    fn an_event_that_is_too_long_ends_the_call() {
        let text = stream(&[json!("x".repeat(1_000_000))]);
        assert_eq!(error(&text).kind, ErrorKind::Network);
    }

    #[test]
    fn an_error_inside_the_stream_is_an_error() {
        for body in [
            r#"{"object":"error","message":"SECRET","type":"x","code":"3000"}"#,
            r#"{"error":{"message":"SECRET","code":"3000"}}"#,
        ] {
            let error = error(&format!("data: {body}\n\n{}", finish("stop")));
            assert_eq!(error.kind, ErrorKind::Overloaded);
            assert_eq!(error.charged, Charged::Unknown);
            assert_eq!(error.code.as_deref(), Some("3000"));
            assert!(!format!("{error:?}").contains("SECRET"));
        }
        for (code, kind) in [
            ("3059", ErrorKind::ContextTooLong),
            ("2308", ErrorKind::Billing),
        ] {
            let known = json!({ "object": "error", "code": code });
            assert_eq!(error(&format!("data: {known}\n\n")).kind, kind);
        }
        // A code that is not a code could be text of the user.
        let odd = error(
            r#"data: {"object":"error","code":"It says: SECRET"}

"#,
        );
        assert_eq!(odd.code, None);
    }

    #[test]
    fn the_text_before_an_error_is_not_lost() {
        let whole = stream(&[json!("One")]);
        let text = whole.replace(&finish("stop"), "data: {broken\n\n");
        let mut events = Vec::new();
        let result = Decoder::default().push(text.as_bytes(), &mut events);
        assert!(result.is_err());
        let text = "One".into();
        assert_eq!(events[1], Event::PartDelta { position: 0, text });
    }

    #[test]
    fn what_is_not_understood_is_an_error() {
        for data in ["{broken", "7", "[]"] {
            let error = error(&format!("data: {data}\n\n{}", finish("stop")));
            assert_eq!(
                (error.kind, error.charged),
                (ErrorKind::Network, Charged::Unknown)
            );
        }
    }
}
