//! Reads server-sent events: <https://html.spec.whatwg.org/multipage/server-sent-events.html>.

/// The most that an event can hold.
const MAX_EVENT: usize = 1_000_000;

#[derive(Debug, PartialEq, Eq)]
pub struct TooLong;

#[derive(Default)]
pub struct SseReader {
    line: Vec<u8>,
    /// Data of the event that is not finished.
    data: Option<Vec<u8>>,
}

impl SseReader {
    /// Returns the data of the events that end in these bytes.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, TooLong> {
        let mut events = Vec::new();
        for piece in bytes.split_inclusive(|byte| *byte == b'\n') {
            self.line.extend_from_slice(piece);
            if self.line.len() > MAX_EVENT + "data: \r\n".len() {
                return Err(TooLong);
            }
            if piece.ends_with(b"\n") {
                events.extend(self.end_line()?);
                self.line.clear();
            }
        }
        Ok(events)
    }

    fn end_line(&mut self) -> Result<Option<Vec<u8>>, TooLong> {
        let line = self.line.strip_suffix(b"\n").unwrap_or(&self.line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            return Ok(self.data.take());
        }
        let value = match line.strip_prefix(b"data") {
            Some([]) => &[],
            Some([b':', b' ', value @ ..] | [b':', value @ ..]) => value,
            _ => return Ok(None),
        };
        match &mut self.data {
            Some(data) => {
                data.push(b'\n');
                data.extend_from_slice(value);
            }
            None => self.data = Some(value.to_vec()),
        }
        let length = self.data.as_ref().map_or(0, Vec::len);
        if length > MAX_EVENT {
            return Err(TooLong);
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<String> {
        let events = SseReader::default().push(text.as_bytes()).unwrap();
        let text = |event| String::from_utf8(event).unwrap();
        events.into_iter().map(text).collect()
    }

    #[test]
    fn events_end_with_an_empty_line() {
        assert_eq!(read("data: one\n\ndata:two\n\n"), ["one", "two"]);
        assert_eq!(read("data: one\r\n\r\n"), ["one"]);
        assert_eq!(read("data: one\ndata:  two\n\n"), ["one\n two"]);
        assert_eq!(read("data: not finished\n"), [""; 0]);
    }

    #[test]
    fn other_lines_are_ignored() {
        let text = ": hello\n\nevent: x\nid: 1\nretry: 5\n\n\n\ndatabase: x\n\ndata: one\n: y\n\n";
        assert_eq!(read(text), ["one"]);
        assert_eq!(read("data\n\ndata:\n\n"), ["", ""]);
    }

    #[test]
    fn an_event_has_a_limit() {
        let mut reader = SseReader::default();
        let long = [b"data: ".as_slice(), &vec![b'x'; MAX_EVENT], b"\n\n"].concat();
        assert_eq!(reader.push(&long).unwrap()[0].len(), MAX_EVENT);
        // One line that never ends, many short lines, and a comment.
        for piece in ["x", "data: x\n", ": x"] {
            let mut reader = SseReader::default();
            let pieces = piece.repeat(1_000);
            let result =
                (0..=MAX_EVENT / 1_000).try_for_each(|_| reader.push(pieces.as_bytes()).map(drop));
            assert_eq!(result, Err(TooLong), "{piece}");
        }
    }
}
