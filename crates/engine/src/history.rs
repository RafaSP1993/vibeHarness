//! What is sent to the model.

use domain::{Labels, Part, PartBody};
use providers::Sent;
use store::{PastReply, PastTurn};

/// The instructions of the harness. A new text needs a new `POLICY_VERSION`.
pub const POLICY: &str = "You are the assistant of a desktop app. Answer in the language of the \
user, clearly and to the point. You can use Markdown. You have no tools: you cannot open files, \
visit web pages or act outside this conversation, so say it if you are asked to. If you do not \
know something, say so.";
pub const POLICY_VERSION: u32 = 1;

/// Tokens that a message can add around its text.
const FRAME: u64 = 16;
const MARGIN: u64 = 1_000;

pub struct Prompt {
    pub sent: Vec<Sent>,
    /// The most that it can be. A token is never less than one byte.
    pub tokens: u64,
    /// Of all that the model will read.
    pub labels: Labels,
}

/// The turns to answer the last one, without its earlier reply: it is asked again.
pub fn to_answer(mut turns: Vec<PastTurn>) -> Vec<PastTurn> {
    if let Some(last) = turns.last_mut() {
        last.reply = None;
    }
    turns
}

/// `format` is the one of the records that the provider accepts.
pub fn build(turns: &[PastTurn], format: &str) -> Prompt {
    let mut prompt = Prompt {
        sent: Vec::new(),
        tokens: size(POLICY.len()),
        labels: Labels::default(),
    };
    for turn in turns {
        let question = text(&turn.question);
        prompt.tokens = prompt.tokens.saturating_add(size(question.len()));
        prompt.sent.push(Sent::User(question));
        prompt.see(&turn.question);
        let Some(reply) = &turn.reply else {
            continue;
        };
        if let Some(sent) = answer(reply, format) {
            let length = match &sent {
                Sent::User(text) | Sent::Reply(text) => text.len(),
                Sent::Replay(record) => record.len(),
            };
            prompt.tokens = prompt.tokens.saturating_add(size(length));
            prompt.sent.push(sent);
            prompt.see(&reply.parts);
        }
        // The provider already counted up to here.
        if let Some(counted) = counted(reply) {
            prompt.tokens = counted.saturating_add(FRAME);
        }
    }
    prompt.tokens = prompt.tokens.saturating_add(MARGIN);
    prompt
}

impl Prompt {
    fn see(&mut self, parts: &[Part]) {
        for part in parts {
            self.labels = self.labels.join(part.labels());
        }
    }
}

/// The most tokens of a message with this length.
pub fn size(bytes: usize) -> u64 {
    (bytes as u64).saturating_add(FRAME)
}

fn counted(reply: &PastReply) -> Option<u64> {
    let usage = &reply.usage;
    let read = usage.input_uncached?;
    let cache = usage.cache_read.unwrap_or(0);
    let cache = cache.saturating_add(usage.cache_write.unwrap_or(0));
    Some(read.saturating_add(cache).saturating_add(usage.output?))
}

/// A reply without text has nothing to say.
fn answer(reply: &PastReply, format: &str) -> Option<Sent> {
    let text = text(&reply.parts);
    if text.is_empty() {
        return None;
    }
    match &reply.replay {
        Some(replay) if reply.complete && replay.format == format => {
            Some(Sent::Replay(replay.body.clone()))
        }
        _ => Some(Sent::Reply(text)),
    }
}

/// Only the visible text: no reasoning.
fn text(parts: &[Part]) -> String {
    let texts = parts.iter().filter_map(|part| match part.body() {
        PartBody::Text(text) => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

#[cfg(test)]
mod tests {
    use domain::{Replay, Usage};

    use super::*;

    fn turn(question: &str, reply: Option<PastReply>) -> PastTurn {
        PastTurn {
            question: vec![Part::from_user(question.into())],
            reply,
        }
    }

    fn reply(complete: bool, bodies: &[PartBody]) -> PastReply {
        let part = |body: &PartBody| Part::from_model(body.clone(), Labels::default());
        PastReply {
            complete,
            parts: bodies.iter().map(part).collect(),
            usage: Usage::default(),
            replay: complete.then(|| Replay {
                format: "x.v1".into(),
                body: b"record".to_vec(),
            }),
        }
    }

    fn sent(turns: &[PastTurn], format: &str) -> Vec<String> {
        let show = |sent: &Sent| match sent {
            Sent::User(text) => format!("user {text}"),
            Sent::Reply(text) => format!("reply {text}"),
            Sent::Replay(body) => format!("replay {}", String::from_utf8_lossy(body)),
        };
        build(turns, format).sent.iter().map(show).collect()
    }

    #[test]
    fn a_cut_reply_goes_back_without_reasoning() {
        let bodies = [
            PartBody::Reasoning("Mmm".into()),
            PartBody::Text("One".into()),
        ];
        let cut = turn("a", Some(reply(false, &bodies)));
        assert_eq!(sent(&[cut], "x.v1"), ["user a", "reply One"]);
        let whole = turn("a", Some(reply(true, &bodies)));
        assert_eq!(
            sent(std::slice::from_ref(&whole), "x.v1"),
            ["user a", "replay record"]
        );
        // Another provider does not understand the record.
        assert_eq!(sent(&[whole], "y.v1"), ["user a", "reply One"]);
    }

    #[test]
    fn a_reply_without_text_is_left_out() {
        for bodies in [&[][..], &[PartBody::Reasoning("Mmm".into())]] {
            for complete in [false, true] {
                let turns = [turn("a", Some(reply(complete, bodies))), turn("b", None)];
                assert_eq!(sent(&turns, "x.v1"), ["user a", "user b"]);
            }
        }
    }

    #[test]
    fn the_size_is_never_too_low() {
        let empty = build(&[], "x.v1").tokens;
        assert!(empty >= POLICY.len() as u64 + 1_000);
        let one = turn("ñ", None);
        assert!(build(std::slice::from_ref(&one), "x.v1").tokens >= empty + 2);

        let mut known = reply(true, &[PartBody::Text("x".into())]);
        known.usage = Usage {
            input_uncached: Some(10_000),
            cache_read: Some(20_000),
            output: Some(500),
            ..Usage::default()
        };
        let turns = [one.clone(), turn("x", Some(known.clone())), one];
        let tokens = build(&turns, "x.v1").tokens;
        assert!((31_502..31_600).contains(&tokens), "{tokens}");
        known.usage.input_uncached = Some(u64::MAX);
        assert_eq!(build(&[turn("x", Some(known))], "x.v1").tokens, u64::MAX);
    }

    #[test]
    fn the_labels_of_all_are_joined() {
        let mut marked = turn("a", Some(reply(true, &[])));
        let labels = Labels {
            private: true,
            untrusted: false,
        };
        let body = PartBody::Text("x".into());
        marked.reply.as_mut().unwrap().parts = vec![Part::from_model(body, labels)];
        assert_eq!(build(&[marked, turn("b", None)], "x.v1").labels, labels);
    }
}
