use domain::{CallError, ErrorKind, Event, PartKind, Replay, StopReason, Usage};
use serde_json::{Map, Value, json};

use super::FORMAT;
use super::errors::from_event;
use super::request::is_returnable;
use crate::http::{Decode, failed, shorten};
use crate::parts::Writer;
use crate::sse::SseReader;

/// Turns the stream of a reply into events, and gathers what must be sent back later.
#[derive(Default)]
pub struct Decoder {
    reader: SseReader,
    writer: Writer,
    open: Option<Step>,
    steps: Vec<Value>,
    done: bool,
}

/// What is being written.
enum Step {
    Output { text: String },
    Thought { summary: String, signature: String },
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
        Ok(Replay {
            format: FORMAT.into(),
            body: Value::Array(self.steps).to_string().into_bytes(),
        })
    }
}

impl Decoder {
    fn event(&mut self, data: &[u8], events: &mut Vec<Event>) -> Result<(), CallError> {
        let event: Map<String, Value> =
            serde_json::from_slice(data).map_err(|_| failed(ErrorKind::Network))?;
        let event = Value::Object(event);
        match event["event_type"].as_str().unwrap_or_default() {
            "step.start" => self.start(&event["step"], events),
            "step.delta" => self.delta(&event["delta"], events),
            "step.stop" => self.stop(events),
            "interaction.completed" => self.finish(&event["interaction"], events)?,
            "error" => return Err(from_event(&event["error"])),
            _ => {}
        }
        Ok(())
    }

    fn start(&mut self, step: &Value, events: &mut Vec<Event>) {
        self.stop(events);
        let list = match step["type"].as_str().unwrap_or("?") {
            "model_output" => {
                let text = String::new();
                self.open = Some(Step::Output { text });
                &step["content"]
            }
            "thought" => {
                self.open = Some(Step::Thought {
                    summary: String::new(),
                    signature: step["signature"].as_str().unwrap_or_default().into(),
                });
                &step["summary"]
            }
            other => return self.writer.write(unknown(other), "", events),
        };
        for item in list.as_array().into_iter().flatten() {
            self.add(item, events);
        }
    }

    fn delta(&mut self, delta: &Value, events: &mut Vec<Event>) {
        match delta["type"].as_str().unwrap_or_default() {
            "thought_summary" => self.add(&delta["content"], events),
            "thought_signature" => {
                if let (Some(Step::Thought { signature, .. }), Some(text)) =
                    (&mut self.open, delta["signature"].as_str())
                {
                    *signature = text.into();
                }
            }
            // The sources of a text.
            "text_annotation_delta" => {}
            _ => self.add(delta, events),
        }
    }

    /// Adds a piece to the open step.
    fn add(&mut self, item: &Value, events: &mut Vec<Event>) {
        let (kind, all) = match &mut self.open {
            Some(Step::Output { text }) => (PartKind::Text, text),
            Some(Step::Thought { summary, .. }) => (PartKind::Reasoning, summary),
            None => return,
        };
        match (item["type"].as_str(), item["text"].as_str()) {
            (Some("text"), Some(text)) => {
                all.push_str(text);
                self.writer.write(kind, text, events);
            }
            (kind, _) => self.writer.write(unknown(kind.unwrap_or("?")), "", events),
        }
    }

    fn stop(&mut self, events: &mut Vec<Event>) {
        self.writer.close(events);
        let texts = |text: String| match text.as_str() {
            "" => json!([]),
            _ => json!([{ "type": "text", "text": text }]),
        };
        let step = self.open.take().map(|step| match step {
            Step::Output { text } => json!({ "type": "model_output", "content": texts(text) }),
            Step::Thought { summary, signature } => {
                json!({ "type": "thought", "summary": texts(summary), "signature": signature })
            }
        });
        // Google could refuse the whole conversation for the rest.
        self.steps.extend(step.filter(is_returnable));
    }

    fn finish(&mut self, reply: &Value, events: &mut Vec<Event>) -> Result<(), CallError> {
        self.stop(events);
        if reply["usage"].is_object() {
            events.push(Event::Usage(read_usage(&reply["usage"])));
        }
        let status = reply["status"].as_str().unwrap_or_default();
        let reason = match status {
            "completed" => StopReason::Completed,
            "incomplete" => StopReason::MaxOutput,
            "requires_action" => StopReason::ToolCalls,
            "failed" => return Err(failed(ErrorKind::Overloaded)),
            _ => StopReason::Other,
        };
        let original = shorten(status);
        events.push(Event::Finished { reason, original });
        self.done = true;
        Ok(())
    }
}

fn unknown(kind: &str) -> PartKind {
    PartKind::Unknown {
        provider: "gemini".into(),
        kind: shorten(kind),
    }
}

/// The thoughts are charged like the output, but counted apart. It does not say how many tokens it
/// wrote to the cache, so we count all the new ones, which is the dearer.
fn read_usage(usage: &Value) -> Usage {
    let count = |name: &str| usage[name].as_u64();
    let cached = count("total_cached_tokens").unwrap_or(0);
    let new = count("total_input_tokens").and_then(|all| all.checked_sub(cached));
    let thoughts = count("total_thought_tokens");
    let output = count("total_output_tokens");
    Usage {
        input_uncached: new.and(Some(0)),
        cache_read: new.and(Some(cached)),
        cache_write: new,
        output: output.and_then(|output| output.checked_add(thoughts.unwrap_or(0))),
        reasoning: thoughts,
    }
}

#[cfg(test)]
mod tests {
    use domain::{Charged, ErrorKind, PartKind, StopReason, Usage};
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::{Decoded, parts, reason, usage};

    const TEXT: &str = include_str!("../fixtures/gemini/text.txt");
    const REASONING: &str = include_str!("../fixtures/gemini/reasoning.txt");
    const CUT: &str = include_str!("../fixtures/gemini/cut.txt");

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

    fn end(status: &str) -> Value {
        json!({ "event_type": "interaction.completed", "interaction": { "status": status } })
    }

    fn step(step: &Value, deltas: &[Value]) -> Vec<Value> {
        let start = json!({ "event_type": "step.start", "index": 0, "step": step });
        let delta = |delta| json!({ "event_type": "step.delta", "index": 0, "delta": delta });
        let stop = json!({ "event_type": "step.stop", "index": 0 });
        let deltas = deltas.iter().map(delta);
        std::iter::once(start).chain(deltas).chain([stop]).collect()
    }

    fn said(text: &str) -> Value {
        json!({ "type": "model_output", "content": [{ "type": "text", "text": text }] })
    }

    fn record(replay: &Replay) -> Value {
        serde_json::from_slice(&replay.body).unwrap()
    }

    #[test]
    fn any_split_gives_the_same_events() {
        for reply in [TEXT, REASONING, CUT] {
            let whole = read(reply).unwrap();
            for cut in 0..reply.len() {
                let (left, right) = reply.as_bytes().split_at(cut);
                assert_eq!(decode([left, right]).unwrap(), whole, "{cut}");
            }
        }
    }

    #[test]
    fn a_thought_without_summary_is_kept_but_not_shown() {
        let (events, replay) = read(TEXT).unwrap();
        let expected = "El café está listo ☕, señora Núñez.";
        assert_eq!(parts(&events), [(PartKind::Text, expected.into())]);
        assert_eq!(reason(&events), (StopReason::Completed, "completed"));
        assert_eq!(replay.format, "gemini.interactions.v1");
        let thought = json!({ "type": "thought", "summary": [], "signature": "SW52ZW50ZWQ=" });
        assert_eq!(record(&replay), json!([thought, said(expected)]));
    }

    #[test]
    fn the_summary_of_a_thought_is_reasoning() {
        let (events, replay) = read(REASONING).unwrap();
        let thought = "17 por 20 es 340.\n\n17 por 3 es 51.";
        assert_eq!(
            parts(&events),
            [
                (PartKind::Reasoning, thought.into()),
                (PartKind::Text, "17 por 23 es 391.".into()),
            ]
        );
        let summary = json!([{ "type": "text", "text": thought }]);
        let thought = json!({ "type": "thought", "summary": summary, "signature": "SW52ZW50ZWQ=" });
        assert_eq!(record(&replay), json!([thought, said("17 por 23 es 391.")]));
    }

    #[test]
    fn a_step_can_start_with_text() {
        let delta = json!({ "type": "text", "text": " dos" });
        let list = [step(&said("Uno"), &[delta]), vec![end("completed")]].concat();
        let (events, replay) = read(&stream(&list)).unwrap();
        assert_eq!(parts(&events), [(PartKind::Text, "Uno dos".into())]);
        assert_eq!(record(&replay), json!([said("Uno dos")]));
    }

    /// Google counts them apart.
    #[test]
    fn thoughts_are_charged_as_output() {
        let (events, _) = read(REASONING).unwrap();
        let expected = Usage {
            input_uncached: Some(0),
            cache_read: Some(1_200),
            // It does not say how many it wrote, so all the new ones.
            cache_write: Some(340),
            output: Some(160),
            reasoning: Some(140),
        };
        assert_eq!(usage(&events), expected);
        let read = |usage: Value| {
            let mut end = end("completed");
            end["interaction"]["usage"] = usage;
            self::usage(&read(&stream(&[end])).unwrap().0)
        };
        let simple = read(json!({ "total_input_tokens": 10, "total_output_tokens": 5 }));
        assert_eq!((simple.cache_write, simple.output), (Some(10), Some(5)));
        // Impossible or missing numbers are unknown, not zero.
        let wrong = json!({ "total_input_tokens": 10, "total_cached_tokens": 11 });
        assert_eq!(read(wrong), Usage::default());
    }

    #[test]
    fn the_status_is_translated() {
        assert_eq!(
            reason(&read(CUT).unwrap().0),
            (StopReason::MaxOutput, "incomplete")
        );
        for (original, expected) in [
            ("completed", StopReason::Completed),
            ("incomplete", StopReason::MaxOutput),
            ("requires_action", StopReason::ToolCalls),
            ("requires_continuation", StopReason::Other),
            ("cancelled", StopReason::Other),
            ("new", StopReason::Other),
        ] {
            let (events, _) = read(&stream(&[end(original)])).unwrap();
            assert_eq!(reason(&events), (expected, original));
        }
        let error = read(&stream(&[end("failed")])).unwrap_err();
        assert_eq!(
            (error.kind, error.charged),
            (ErrorKind::Overloaded, Charged::Unknown)
        );
    }

    #[test]
    fn an_unknown_step_is_kept_as_unknown() {
        let call = step(
            &json!({ "type": "function_call", "id": "x", "name": "y" }),
            &[],
        );
        let image = json!({ "type": "image", "mime_type": "image/png", "data": "x" });
        let text = json!({ "type": "text", "text": "Hola" });
        let output = step(&json!({ "type": "model_output" }), &[image, text]);
        let list = [call, output, vec![end("completed")]].concat();
        let (events, replay) = read(&stream(&list)).unwrap();
        let unknown = |kind: &str| PartKind::Unknown {
            provider: "gemini".into(),
            kind: kind.into(),
        };
        assert_eq!(
            parts(&events),
            [
                (unknown("function_call"), String::new()),
                (unknown("image"), String::new()),
                (PartKind::Text, "Hola".into()),
            ]
        );
        // It would need a result that nobody has.
        assert_eq!(record(&replay), json!([said("Hola")]));
    }

    #[test]
    fn a_strange_step_does_not_spoil_the_record() {
        let delta = json!({ "type": "text", "text": "x" });
        for (odd, deltas) in [
            (json!(7), vec![delta.clone()]),
            (json!(null), vec![delta.clone()]),
            (json!({}), vec![delta.clone()]),
            (json!({ "type": "thought" }), vec![]),
            (json!({ "type": "thought", "signature": 7 }), vec![delta]),
            (
                json!({ "type": "model_output", "content": 7 }),
                vec![json!(7)],
            ),
            (json!({ "type": "model_output" }), vec![]),
        ] {
            let list = [
                step(&odd, &deltas),
                step(&said("Hola"), &[]),
                vec![end("x")],
            ]
            .concat();
            let (_, replay) = read(&stream(&list)).unwrap();
            assert_eq!(record(&replay), json!([said("Hola")]), "{odd}");
        }
    }

    #[test]
    fn new_events_change_nothing() {
        let at = TEXT.rfind("event: step.stop").unwrap();
        let new = r#"data: {"event_type":"new","delta":{"type":"text","text":"x"}}"#;
        let delta = r#"data: {"event_type":"step.delta","delta":{"type":"text_annotation_delta"}}"#;
        // Also what comes after the end.
        let text = [&TEXT[..at], new, "\n\n", delta, "\n\n", &TEXT[at..], TEXT].concat();
        assert_eq!(read(&text), read(TEXT));
    }

    #[test]
    fn an_error_in_the_middle_keeps_the_text() {
        use ErrorKind::*;
        for (code, expected) in [
            ("service_unavailable", Overloaded),
            ("gateway_timeout", Overloaded),
            ("rate_limit_exceeded", RateLimit),
            ("payment_required", Billing),
            ("authentication", Auth),
            ("safety", ContentPolicy),
            ("recitation", ContentPolicy),
            ("invalid_request", InvalidRequest),
            ("new_code", Overloaded),
        ] {
            let error = json!({ "code": code, "message": "SECRET" });
            let error = json!({ "event_type": "error", "error": error });
            let at = TEXT.rfind("event: step.stop").unwrap();
            let text = format!("{}event: error\ndata: {error}\n\n", &TEXT[..at]);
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

    #[test]
    fn a_stream_without_its_last_event_is_an_error() {
        let end = TEXT.find("event: interaction.completed").unwrap();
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
