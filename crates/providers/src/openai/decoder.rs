use domain::{CallError, ErrorKind, Event, PartKind, Replay, StopReason, Usage};
use serde_json::{Map, Value};

use super::FORMAT;
use super::errors::from_event;
use super::request::returnable;
use crate::http::{Decode, failed, shorten};
use crate::parts::Writer;
use crate::sse::SseReader;

/// Turns the stream of a reply into events, and gathers what must be sent back later.
#[derive(Default)]
pub struct Decoder {
    reader: SseReader,
    writer: Writer,
    /// The items that are finished.
    items: Vec<Value>,
    refused: bool,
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
        let items = self.items.iter().filter_map(returnable);
        Ok(Replay {
            format: FORMAT.into(),
            body: Value::Array(items.collect()).to_string().into_bytes(),
        })
    }
}

impl Decoder {
    fn event(&mut self, data: &[u8], events: &mut Vec<Event>) -> Result<(), CallError> {
        let event: Map<String, Value> =
            serde_json::from_slice(data).map_err(|_| failed(ErrorKind::Network))?;
        let event = Value::Object(event);
        let delta = event["delta"].as_str().unwrap_or_default();
        let response = &event["response"];
        match event["type"].as_str().unwrap_or_default() {
            "response.output_item.added" => {
                let kind = event["item"]["type"].as_str().unwrap_or("?");
                if !matches!(kind, "message" | "reasoning") {
                    self.writer.write(unknown(kind), "", events);
                }
            }
            "response.output_item.done" => {
                self.writer.close(events);
                self.items.push(event["item"].clone());
            }
            "response.output_text.delta" => self.writer.write(PartKind::Text, delta, events),
            "response.refusal.delta" => {
                self.refused = true;
                self.writer.write(PartKind::Refusal, delta, events);
            }
            // Each part of the summary is a paragraph.
            "response.reasoning_summary_part.added" if event["summary_index"] != 0 => {
                self.writer.write(PartKind::Reasoning, "\n\n", events);
            }
            "response.reasoning_summary_text.delta" => {
                self.writer.write(PartKind::Reasoning, delta, events);
            }
            "response.completed" if self.refused => {
                self.finish(response, StopReason::Refused, "refusal", events);
            }
            "response.completed" => {
                self.finish(response, StopReason::Completed, "completed", events);
            }
            "response.incomplete" => {
                let original = response["incomplete_details"]["reason"].as_str();
                let original = original.unwrap_or("incomplete");
                let reason = match original {
                    "max_output_tokens" => StopReason::MaxOutput,
                    "content_filter" => StopReason::Refused,
                    _ => StopReason::Other,
                };
                self.finish(response, reason, original, events);
            }
            "response.failed" => return Err(from_event(&response["error"])),
            "error" if event["error"].is_object() => return Err(from_event(&event["error"])),
            "error" => return Err(from_event(&event)),
            _ => {}
        }
        Ok(())
    }

    fn finish(
        &mut self,
        response: &Value,
        reason: StopReason,
        original: &str,
        events: &mut Vec<Event>,
    ) {
        self.writer.close(events);
        // An item that was cut can be only here.
        if let Some(output) = response["output"].as_array()
            && output.len() > self.items.len()
        {
            self.items.clone_from(output);
        }
        if response["usage"].is_object() {
            events.push(Event::Usage(read_usage(&response["usage"])));
        }
        let original = shorten(original);
        events.push(Event::Finished { reason, original });
        self.done = true;
    }
}

fn unknown(kind: &str) -> PartKind {
    PartKind::Unknown {
        provider: "openai".into(),
        kind: shorten(kind),
    }
}

/// The input includes what was read from the cache and what was written to it.
fn read_usage(usage: &Value) -> Usage {
    let details = &usage["input_tokens_details"];
    let all = usage["input_tokens"].as_u64();
    let cached = details["cached_tokens"].as_u64().unwrap_or(0);
    let new = all.and_then(|all| all.checked_sub(cached));
    // If it does not say how many it wrote, we count the dearer price.
    let written = details["cache_write_tokens"].as_u64().or(new);
    let uncached = new.and_then(|new| new.checked_sub(written?));
    Usage {
        input_uncached: uncached,
        cache_read: uncached.and(Some(cached)),
        cache_write: uncached.and(written),
        output: usage["output_tokens"].as_u64(),
        reasoning: usage["output_tokens_details"]["reasoning_tokens"].as_u64(),
    }
}

#[cfg(test)]
mod tests {
    use domain::{Charged, ErrorKind, PartKind, StopReason, Usage};
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::{Decoded, parts, reason, usage};

    const TEXT: &str = include_str!("../fixtures/openai/text.txt");
    const REASONING: &str = include_str!("../fixtures/openai/reasoning.txt");
    const CUT: &str = include_str!("../fixtures/openai/cut.txt");
    const REFUSAL: &str = include_str!("../fixtures/openai/refusal.txt");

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

    fn completed(response: &Value) -> Value {
        json!({ "type": "response.completed", "response": response })
    }

    /// An item that arrives whole.
    fn item(item: &Value) -> [Value; 2] {
        ["added", "done"].map(|step| {
            json!({ "type": format!("response.output_item.{step}"), "output_index": 0, "item": item })
        })
    }

    fn said(text: &str) -> Value {
        json!({
            "type": "message", "id": "msg_1", "role": "assistant", "status": "completed",
            "content": [{ "type": "output_text", "text": text, "annotations": [] }],
        })
    }

    fn record(replay: &Replay) -> Value {
        serde_json::from_slice(&replay.body).unwrap()
    }

    #[test]
    fn any_split_gives_the_same_events() {
        for reply in [TEXT, CUT, REFUSAL] {
            let whole = read(reply).unwrap();
            for cut in 0..reply.len() {
                let (left, right) = reply.as_bytes().split_at(cut);
                assert_eq!(decode([left, right]).unwrap(), whole, "{cut}");
            }
        }
        let whole = read(REASONING).unwrap();
        assert_eq!(decode(REASONING.as_bytes().chunks(1)).unwrap(), whole);
    }

    #[test]
    fn a_text_is_one_part() {
        let (events, replay) = read(TEXT).unwrap();
        let expected = "El café está listo ☕, señora Núñez.";
        assert_eq!(parts(&events), [(PartKind::Text, expected.into())]);
        assert_eq!(reason(&events), (StopReason::Completed, "completed"));
        assert_eq!(replay.format, "openai.responses.v1");
        let mut item = said(expected);
        item["id"] = json!("msg_invented");
        item["phase"] = json!("final_answer");
        assert_eq!(record(&replay), json!([item]));
    }

    #[test]
    fn the_reasoning_is_kept_with_its_encrypted_content() {
        let (events, replay) = read(REASONING).unwrap();
        // The parts of the summary are paragraphs.
        let thought = "**Cálculo**\n\n17 por 20 es 340.\n\n17 por 3 es 51.";
        assert_eq!(
            parts(&events),
            [
                (PartKind::Reasoning, thought.into()),
                (PartKind::Text, "17 por 23 es 391.".into()),
            ]
        );
        let record = record(&replay);
        // The one of `added` is not complete.
        assert_eq!(record[0]["encrypted_content"], "SW52ZW50ZWQ=");
        assert_eq!(record[0]["summary"][1]["text"], "17 por 3 es 51.");
        assert_eq!(record[1]["content"][0]["text"], "17 por 23 es 391.");
    }

    #[test]
    fn what_the_last_event_adds_is_kept() {
        // The item was still open when the reply was cut.
        let at = CUT.find("event: response.output_item.done").unwrap();
        let end = CUT.find("event: response.incomplete").unwrap();
        let (_, replay) = read(&[&CUT[..at], &CUT[end..]].concat()).unwrap();
        assert_eq!(record(&replay)[0]["content"][0]["text"], "Uno, dos, tres");
    }

    #[test]
    fn written_tokens_are_not_counted_twice() {
        let (events, _) = read(REASONING).unwrap();
        let expected = Usage {
            input_uncached: Some(40),
            cache_read: Some(1_200),
            cache_write: Some(300),
            output: Some(160),
            reasoning: Some(140),
        };
        assert_eq!(usage(&events), expected);
        let read = |details: Value| {
            let usage = json!({
                "input_tokens": 100, "input_tokens_details": details, "output_tokens": 5,
            });
            let text = stream(&[completed(&json!({ "usage": usage }))]);
            let read = self::usage(&read(&text).unwrap().0);
            (read.input_uncached, read.cache_read, read.cache_write)
        };
        // If it does not say how many it wrote, all the new ones, which is the dearer.
        let cached = json!({ "cached_tokens": 60 });
        assert_eq!(read(cached), (Some(0), Some(60), Some(40)));
        // Impossible numbers are unknown, not zero.
        let wrong = json!({ "cached_tokens": 60, "cache_write_tokens": 41 });
        assert_eq!(read(wrong), (None, None, None));
        let wrong = json!({ "cached_tokens": u64::MAX, "cache_write_tokens": 41 });
        assert_eq!(read(wrong), (None, None, None));
    }

    #[test]
    fn the_reason_to_stop_is_translated() {
        assert_eq!(
            reason(&read(CUT).unwrap().0),
            (StopReason::MaxOutput, "max_output_tokens")
        );
        for (original, expected) in [
            ("max_output_tokens", StopReason::MaxOutput),
            ("content_filter", StopReason::Refused),
            ("new", StopReason::Other),
        ] {
            let response = json!({ "incomplete_details": { "reason": original } });
            let event = json!({ "type": "response.incomplete", "response": response });
            let (events, _) = read(&stream(&[event])).unwrap();
            assert_eq!(reason(&events), (expected, original));
        }
    }

    #[test]
    fn a_refusal_is_not_a_success_with_text() {
        let (events, _) = read(REFUSAL).unwrap();
        let text = "No puedo ayudar con eso.";
        assert_eq!(parts(&events), [(PartKind::Refusal, text.into())]);
        assert_eq!(reason(&events), (StopReason::Refused, "refusal"));
    }

    #[test]
    fn an_unknown_item_is_kept_as_unknown() {
        let call = json!({ "type": "function_call", "call_id": "x", "name": "y" });
        let items = [item(&call), item(&said("Hola"))].concat();
        let end = completed(&json!({ "output": [call] }));
        let (events, replay) = read(&stream(&[&items[..], &[end]].concat())).unwrap();
        let kind = PartKind::Unknown {
            provider: "openai".into(),
            kind: "function_call".into(),
        };
        assert_eq!(parts(&events), [(kind, String::new())]);
        // It would need a result that nobody has.
        assert_eq!(record(&replay), json!([said("Hola")]));
    }

    #[test]
    fn a_strange_item_does_not_spoil_the_record() {
        for odd in [
            json!(7),
            json!(null),
            json!({}),
            json!({ "type": "reasoning", "summary": [] }),
            json!({ "type": "reasoning", "summary": 7, "encrypted_content": "x" }),
            json!({ "type": "message", "role": "user", "content": [] }),
            json!({ "type": "message", "role": "assistant", "content": [7] }),
            json!({ "type": "message", "role": "assistant", "content": [] }),
        ] {
            let items = [item(&odd), item(&said("Hola"))].concat();
            let text = stream(&[&items[..], &[completed(&json!({}))]].concat());
            let (_, replay) = read(&text).unwrap();
            assert_eq!(record(&replay), json!([said("Hola")]), "{odd}");
        }
    }

    #[test]
    fn new_events_change_nothing() {
        let more = "data: {\"type\": \"response.new\", \"delta\": \"x\"}\n\n";
        let at = TEXT.find("event: response.output_text.done").unwrap();
        // Also what comes after the end.
        let text = [&TEXT[..at], more, &TEXT[at..], TEXT, "data: {broken\n\n"].concat();
        assert_eq!(read(&text), read(TEXT));
    }

    #[test]
    fn an_error_in_the_middle_keeps_the_text() {
        use ErrorKind::*;
        for (code, expected) in [
            ("server_error", Overloaded),
            ("server_is_overloaded", Overloaded),
            ("rate_limit_exceeded", RateLimit),
            ("insufficient_quota", Billing),
            ("context_length_exceeded", ContextTooLong),
            ("invalid_prompt", InvalidRequest),
            ("new_code", Overloaded),
        ] {
            let error = json!({ "code": code, "message": "SECRET" });
            let response = json!({ "status": "failed", "error": error });
            for event in [
                json!({ "type": "response.failed", "response": response }),
                json!({ "type": "error", "code": code, "message": "SECRET", "param": null }),
                json!({ "type": "error", "error": error }),
            ] {
                let at = TEXT.find("event: response.output_text.done").unwrap();
                let text = format!("{}data: {event}\n\n", &TEXT[..at]);
                let mut events = Vec::new();
                let error = Decoder::default().push(text.as_bytes(), &mut events);
                let error = error.unwrap_err();
                assert_eq!((error.kind, error.charged), (expected, Charged::Unknown));
                assert_eq!(error.code.as_deref(), Some(code));
                assert!(!format!("{error:?}").contains("SECRET"));
                let text = ", señora Núñez.".into();
                assert_eq!(events.last(), Some(&Event::PartDelta { position: 0, text }));
            }
        }
    }

    #[test]
    fn a_stream_without_its_last_event_is_an_error() {
        let end = TEXT.find("event: response.completed").unwrap();
        for text in [&TEXT[..end], &TEXT[..400], "", "data: [DONE]\n\n"] {
            let error = read(text).unwrap_err();
            assert_eq!(
                (error.kind, error.charged),
                (ErrorKind::Network, Charged::Unknown)
            );
        }
    }

    #[test]
    fn what_is_not_understood_is_an_error() {
        for data in ["{broken", "7", "[]"] {
            let error = read(&format!("data: {data}\n\n{TEXT}")).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Network, "{data}");
        }
    }
}
