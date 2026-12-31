//! Reads JSON values, each one in its line: <https://github.com/ndjson/ndjson-spec>.

/// The most that a line can hold.
const MAX_LINE: usize = 1_000_000;

#[derive(Debug, PartialEq, Eq)]
pub struct TooLong;

#[derive(Default)]
pub struct LineReader {
    line: Vec<u8>,
}

impl LineReader {
    /// Returns the lines that end in these bytes, without the empty ones.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, TooLong> {
        let mut lines = Vec::new();
        for piece in bytes.split_inclusive(|byte| *byte == b'\n') {
            self.line.extend_from_slice(piece);
            if self.line.len() > MAX_LINE + "\r\n".len() {
                return Err(TooLong);
            }
            if piece.ends_with(b"\n") {
                let line = std::mem::take(&mut self.line);
                let line = line.trim_ascii_end();
                if !line.is_empty() {
                    lines.push(line.to_vec());
                }
            }
        }
        Ok(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_given_when_it_ends() {
        let mut reader = LineReader::default();
        assert_eq!(reader.push(b"{\"a\"").unwrap(), [b""; 0]);
        assert_eq!(
            reader.push(b":1}\n{}\r\n\n[").unwrap(),
            [&b"{\"a\":1}"[..], b"{}"]
        );
        assert_eq!(reader.push(b"]\n").unwrap(), [b"[]"]);
    }

    #[test]
    fn a_line_without_end_is_cut() {
        let mut reader = LineReader::default();
        let long = [vec![b'x'; MAX_LINE], b"\n".to_vec()].concat();
        assert_eq!(reader.push(&long).unwrap()[0].len(), MAX_LINE);
        let piece = [b'x'; 1_000];
        let result = (0..=MAX_LINE / 1_000).try_for_each(|_| reader.push(&piece).map(drop));
        assert_eq!(result, Err(TooLong));
    }
}
