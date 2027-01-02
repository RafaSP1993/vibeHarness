use domain::{CallError, ErrorKind, Event, PartKind, Replay, StopReason, Usage};
use serde_json::{Map, Value, json};

use super::FORMAT;
use super::errors::from_event;
use super::request::is_returnable;
use crate::http::{Decode, failed, read_code, shorten};
use crate::parts::Writer;
use crate::sse::SseReader;

/// Turns the stream of a reply into events, and gathers what must be sent back later.
#[derive(Default)]
pub struct Decoder {
    reader: SseReader,
    writer: Writer,
    /// The block that is being written.
    open: Option<Value>,
    content: Vec<Value>,
    /// The last total of each kind of token.
    usage: Map<String, Value>,
    end: Option<(StopReason, String)>,
    done: bool,
}

impl Decode for Decoder {
    fn push(&mut self, bytes: &[u8], events: &mut Vec<Event>) -> Result<(), CallError> {
        let read = self.reader.push(bytes);
        for data in read.map_err(|_| failed(ErrorKind::Network))? {
            if self.done {
                break;
            }
            self.event(&data, events)?;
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
        let message = json!({ "role": "assistant", "content": self.content });
        Ok(Replay {
            format: FORMAT.into(),
            body: message.to_string().into_bytes(),
        })
    }
}

impl Decoder {
    fn event(&mut self, data: &[u8], events: &mut Vec<Event>) -> Result<(), CallError> {
        let event: Map<String, Value> =
            serde_json::from_slice(data).map_err(|_| failed(ErrorKind::Network))?;
        let event = Value::Object(event);
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => {
                // Its output is only what was written until now, and a cut reply would keep it.
                let mut usage = event["message"]["usage"].clone();
                if let Some(usage) = usage.as_object_mut() {
                    usage.remove("output_tokens");
                }
                self.count(&usage, events);
            }
            "content_block_start" => self.start(&event["content_block"], events),
            "content_block_delta" => self.delta(&event["delta"], events)?,
            "content_block_stop" => self.stop(events),
            "message_delta" => {
                self.count(&event["usage"], events);
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.end = Some(read_end(reason, &event["delta"]["stop_details"]));
                }
            }
            "message_stop" => {
                let (reason, original) = self.end.take().ok_or(failed(ErrorKind::Network))?;
                self.stop(events);
                events.push(Event::Finished { reason, original });
                self.done = true;
            }
            "error" => return Err(from_event(&event["error"])),
            _ => {}
        }
        Ok(())
    }

    fn start(&mut self, block: &Value, events: &mut Vec<Event>) {
        self.stop(events);
        let (kind, text) = match block["type"].as_str().unwrap_or("?") {
            "text" => (PartKind::Text, &block["text"]),
            "thinking" => (PartKind::Reasoning, &block["thinking"]),
            // There is nothing to show.
            "redacted_thinking" => (PartKind::Reasoning, &Value::Null),
            other => {
                let provider = "anthropic".into();
                let kind = shorten(other);
                (PartKind::Unknown { provider, kind }, &Value::Null)
            }
        };
        self.writer
            .write(kind, text.as_str().unwrap_or_default(), events);
        self.open = Some(saved(block));
    }

    fn delta(&mut self, delta: &Value, events: &mut Vec<Event>) -> Result<(), CallError> {
        let block = self.open.as_mut().ok_or(failed(ErrorKind::Network))?;
        let (name, kind) = match delta["type"].as_str() {
            Some("text_delta") => ("text", Some(PartKind::Text)),
            Some("thinking_delta") => ("thinking", Some(PartKind::Reasoning)),
            Some("signature_delta") => ("signature", None),
            _ => return Ok(()),
        };
        if let (Some(Value::String(field)), Some(text)) =
            (block.get_mut(name), delta[name].as_str())
        {
            field.push_str(text);
            if let Some(kind) = kind {
                self.writer.write(kind, text, events);
            }
        }
        Ok(())
    }

    fn stop(&mut self, events: &mut Vec<Event>) {
        self.writer.close(events);
        // Claude would refuse the whole conversation for an empty text, or for a tool without result.
        let block = self.open.take();
        let block = block.filter(|block| is_returnable(block) && block["text"] != "");
        self.content.extend(block);
    }

    /// The counts are totals. An event can bring only some of them.
    fn count(&mut self, usage: &Value, events: &mut Vec<Event>) {
        let Some(usage) = usage.as_object() else {
            return;
        };
        for (name, value) in usage.iter().filter(|(_, value)| !value.is_null()) {
            self.usage.insert(name.clone(), value.clone());
        }
        let count = |name: &str| self.usage.get(name).and_then(Value::as_u64);
        let details = self.usage.get("output_tokens_details");
        events.push(Event::Usage(Usage {
            input_uncached: count("input_tokens"),
            cache_read: count("cache_read_input_tokens"),
            cache_write: count("cache_creation_input_tokens"),
            output: count("output_tokens"),
            reasoning: details.and_then(|details| details["thinking_tokens"].as_u64()),
        }));
    }
}

/// What we keep of a block. The rest of its fields could be refused later.
fn saved(block: &Value) -> Value {
    let mut block = block.clone();
    if let Some(fields) = block.as_object_mut() {
        fields.retain(|name, _| {
            matches!(
                name.as_str(),
                "type" | "text" | "thinking" | "signature" | "data"
            )
        });
    }
    if block["type"] == "thinking" && block["signature"].is_null() {
        block["signature"] = json!("");
    }
    block
}

/// Of a refusal, its category. Its explanation is not ours.
fn read_end(reason: &str, details: &Value) -> (StopReason, String) {
    let original = shorten(reason);
    match reason {
        "end_turn" | "stop_sequence" => (StopReason::Completed, original),
        "max_tokens" => (StopReason::MaxOutput, original),
        "model_context_window_exceeded" => (StopReason::ContextFull, original),
        "refusal" => {
            let category = read_code(&details["category"]);
            (StopReason::Refused, category.unwrap_or(original))
        }
        "tool_use" => (StopReason::ToolCalls, original),
        _ => (StopReason::Other, original),
    }
}

#[cfg(test)]
mod tests {
    use domain::{Charged, ErrorKind, PartKind, StopReason, Usage};
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::{Decoded, parts, reason, usage};

    const TEXT: &str = include_str!("../fixtures/anthropic/text.txt");
    const REASONING: &str = include_str!("../fixtures/anthropic/reasoning.txt");
    const CUT: &str = include_str!("../fixtures/anthropic/cut.txt");
    const REFUSAL: &str = include_str!("../fixtures/anthropic/refusal.txt");
    const REFUSAL_MIDDLE: &str = include_str!("../fixtures/anthropic/refusal-middle.txt");

    fn decode<'a>(pieces: impl IntoIterator<Item = &'a [u8]>) -> Decoded {
        crate::testing::decode::<Decoder>(pieces)
    }

    fn read(text: &str) -> Decoded {
        decode([text.as_bytes()])
    }

    fn stream(events: &[Value]) -> String {
        events
            .iter()
            .map(|event| format!("data: {event}\n\n"))
            .collect()
    }

    fn end(reason: &str) -> [Value; 2] {
        [
            json!({ "type": "message_delta", "delta": { "stop_reason": reason } }),
            json!({ "type": "message_stop" }),
        ]
    }

    /// A block that arrives whole.
    fn block(block: &Value) -> [Value; 2] {
        [
            json!({ "type": "content_block_start", "index": 0, "content_block": block }),
            json!({ "type": "content_block_stop", "index": 0 }),
        ]
    }

    fn content(replay: &Replay) -> Value {
        let message: Value = serde_json::from_slice(&replay.body).unwrap();
        assert_eq!(message["role"], "assistant");
        message["content"].clone()
    }

    #[test]
    fn any_split_gives_the_same_events() {
        for reply in [TEXT, REASONING, CUT, REFUSAL, REFUSAL_MIDDLE] {
            let whole = read(reply).unwrap();
            for cut in 0..reply.len() {
                let (left, right) = reply.as_bytes().split_at(cut);
                assert_eq!(decode([left, right]).unwrap(), whole, "{cut}");
            }
        }
    }

    #[test]
    fn a_text_is_one_part() {
        let (events, replay) = read(TEXT).unwrap();
        let expected = "El café está listo ☕, señora Núñez.";
        assert_eq!(parts(&events), [(PartKind::Text, expected.into())]);
        assert_eq!(reason(&events), (StopReason::Completed, "end_turn"));
        assert_eq!(replay.format, "anthropic.messages.v1");
        assert_eq!(
            content(&replay),
            json!([{ "type": "text", "text": expected }])
        );
    }

    #[test]
    fn the_reasoning_is_kept_with_its_signature() {
        let (events, replay) = read(REASONING).unwrap();
        let thought = "17 por 20 es 340,  y 17 por 3 es 51.";
        assert_eq!(
            parts(&events),
            [
                (PartKind::Reasoning, thought.into()),
                (PartKind::Text, "17 por 23 es 391.".into()),
            ]
        );
        assert_eq!(
            content(&replay),
            json!([
                { "type": "thinking", "thinking": thought, "signature": "SW52ZW50ZWQ=" },
                { "type": "text", "text": "17 por 23 es 391." },
            ])
        );
    }

    #[test]
    fn reasoning_without_text_is_kept_but_not_shown() {
        let empty = json!({ "type": "thinking", "thinking": "", "signature": "QQ==" });
        let hidden = json!({ "type": "redacted_thinking", "data": "Qg==" });
        let text = json!({ "type": "text", "text": "Hola" });
        let blocks = [&empty, &hidden, &text].map(block).concat();
        let (events, replay) = read(&stream(&[&blocks[..], &end("end_turn")].concat())).unwrap();
        assert_eq!(parts(&events), [(PartKind::Text, "Hola".into())]);
        assert_eq!(content(&replay), json!([empty, hidden, text]));
    }

    #[test]
    fn two_blocks_of_text_are_two_parts() {
        let blocks = ["One", "Two"].map(|text| block(&json!({ "type": "text", "text": text })));
        let (events, _) = read(&stream(&[&blocks.concat()[..], &end("x")].concat())).unwrap();
        assert_eq!(parts(&events).len(), 2);
    }

    #[test]
    fn usage_adds_up() {
        // The last totals win, and do not add to the first ones.
        let (events, _) = read(REASONING).unwrap();
        let expected = Usage {
            input_uncached: Some(40),
            cache_read: Some(1_200),
            cache_write: Some(300),
            output: Some(160),
            reasoning: Some(140),
        };
        assert_eq!(usage(&events), expected);
        // Here the end only has the output.
        let (events, _) = read(TEXT).unwrap();
        let expected = Usage {
            input_uncached: Some(25),
            cache_read: Some(0),
            cache_write: Some(0),
            output: Some(15),
            reasoning: None,
        };
        assert_eq!(usage(&events), expected);
        // A reply that is cut already said what it read.
        let cut = &REASONING[..REASONING.find("event: content_block_start").unwrap()];
        let mut events = Vec::new();
        Decoder::default()
            .push(cut.as_bytes(), &mut events)
            .unwrap();
        assert_eq!(usage(&events).cache_write, Some(300));
        // What it wrote is only known at the end. The first count would make it almost free.
        assert_eq!(usage(&events).output, None);
    }

    #[test]
    fn the_reason_to_stop_is_translated() {
        for (original, expected) in [
            ("end_turn", StopReason::Completed),
            ("stop_sequence", StopReason::Completed),
            ("max_tokens", StopReason::MaxOutput),
            ("model_context_window_exceeded", StopReason::ContextFull),
            ("refusal", StopReason::Refused),
            ("tool_use", StopReason::ToolCalls),
            ("pause_turn", StopReason::Other),
            ("new", StopReason::Other),
        ] {
            let (events, _) = read(&stream(&end(original))).unwrap();
            assert_eq!(reason(&events), (expected, original));
        }
        assert_eq!(reason(&read(CUT).unwrap().0).0, StopReason::MaxOutput);
    }

    #[test]
    fn a_refusal_is_not_a_success_with_text() {
        for (reply, count) in [(REFUSAL, 0), (REFUSAL_MIDDLE, 1)] {
            let (events, _) = read(reply).unwrap();
            assert_eq!(reason(&events), (StopReason::Refused, "cyber"));
            assert_eq!(parts(&events).len(), count);
            assert!(!format!("{events:?}").contains("SECRET"));
        }
        // A category with spaces could be text.
        let odd = REFUSAL.replace("\"cyber\"", "\"It says: SECRET\"");
        assert_eq!(reason(&read(&odd).unwrap().0).1, "refusal");
    }

    #[test]
    fn an_unknown_block_is_kept_as_unknown() {
        let odd = json!({ "type": "tool_use", "id": "x", "name": "y", "input": {} });
        let text = json!({ "type": "text", "text": "Hola" });
        let blocks = [&odd, &text].map(block).concat();
        let (events, replay) = read(&stream(&[&blocks[..], &end("tool_use")].concat())).unwrap();
        let kind = PartKind::Unknown {
            provider: "anthropic".into(),
            kind: "tool_use".into(),
        };
        assert_eq!(
            parts(&events),
            [(kind, String::new()), (PartKind::Text, "Hola".into())]
        );
        // It would need a result that nobody has.
        assert_eq!(content(&replay), json!([text]));
    }

    #[test]
    fn new_events_change_nothing() {
        let more = "event: new\ndata: {\"type\": \"new\", \"delta\": 7}\n\n";
        let at = TEXT.find("event: content_block_stop").unwrap();
        let text = [&TEXT[..at], more, &TEXT[at..]].concat();
        assert_eq!(read(&text), read(TEXT));
        // Also a new kind of delta, or what comes after the end.
        let delta = r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"new"}}"#;
        let text = [
            &TEXT[..at],
            delta,
            "\n\n",
            &TEXT[at..],
            TEXT,
            "data: {broken\n\n",
        ]
        .concat();
        assert_eq!(read(&text), read(TEXT));
    }

    #[test]
    fn an_error_in_the_middle_keeps_the_text() {
        use ErrorKind::*;
        for (kind, code, expected) in [
            ("overloaded_error", None, Overloaded),
            ("api_error", None, Overloaded),
            ("timeout_error", None, Overloaded),
            ("rate_limit_error", None, RateLimit),
            (
                "rate_limit_error",
                Some("enforced_spend_limit_reached"),
                Billing,
            ),
            ("billing_error", None, Billing),
            ("authentication_error", None, Auth),
            ("permission_error", None, Auth),
            ("request_too_large", None, ContextTooLong),
            ("invalid_request_error", None, InvalidRequest),
            ("new_error", None, Overloaded),
        ] {
            let details = json!({ "error_code": code });
            let error = json!({ "type": kind, "message": "SECRET", "details": details });
            let error = json!({ "type": "error", "error": error });
            let at = TEXT.find("event: content_block_stop").unwrap();
            let text = format!("{}event: error\ndata: {error}\n\n", &TEXT[..at]);
            let mut events = Vec::new();
            let error = Decoder::default().push(text.as_bytes(), &mut events);
            let error = error.unwrap_err();
            assert_eq!((error.kind, error.charged), (expected, Charged::Unknown));
            assert_eq!(error.code.as_deref(), Some(code.unwrap_or(kind)));
            assert!(!format!("{error:?}").contains("SECRET"));
            let text = ", señora Núñez.".into();
            assert_eq!(events.last(), Some(&Event::PartDelta { position: 0, text }));
        }
    }

    #[test]
    fn a_stream_without_end_is_not_a_success() {
        let stop = TEXT.find("event: message_stop").unwrap();
        let without_reason = stream(&[json!({ "type": "message_stop" })]);
        for text in [&TEXT[..stop], &TEXT[..400], "", &without_reason] {
            let error = read(text).unwrap_err();
            assert_eq!(
                (error.kind, error.charged),
                (ErrorKind::Network, Charged::Unknown)
            );
        }
    }

    #[test]
    fn a_strange_block_does_not_spoil_the_record() {
        let delta = json!({ "type": "text_delta", "text": "x" });
        let delta = json!({ "type": "content_block_delta", "index": 0, "delta": delta });
        for odd in [
            json!(7),
            json!(null),
            json!({}),
            json!({ "type": "text", "text": 5 }),
            json!({ "type": "text", "text": "" }),
            json!({ "type": "thinking", "text": "x" }),
        ] {
            let [start, stop] = block(&odd);
            let mut list = vec![start];
            if odd["text"] != "" {
                list.push(delta.clone());
            }
            list.push(stop);
            let text = json!({ "type": "text", "text": "Hola" });
            list.extend(block(&text));
            list.extend(end("end_turn"));
            let (_, replay) = read(&stream(&list)).unwrap();
            assert_eq!(content(&replay), json!([text]), "{odd}");
        }
    }

    #[test]
    fn what_is_not_understood_is_an_error() {
        let delta = json!({ "type": "text_delta", "text": "x" });
        let alone = json!({ "type": "content_block_delta", "index": 0, "delta": delta });
        for data in ["{broken", "7", "[]", &alone.to_string()] {
            let error = read(&format!("data: {data}\n\n{TEXT}")).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Network, "{data}");
        }
    }
}
