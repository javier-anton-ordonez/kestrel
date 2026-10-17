//! LSP framing: a `Content-Length` header over a JSON-RPC 2.0 body — KES-51.
//!
//! ```text
//! Content-Length: 58\r\n
//! \r\n
//! {"jsonrpc":"2.0","id":1,"method":"initialize","params":{…}}
//! ```
//!
//! Pure functions over bytes: [`encode`] builds the frame to write, [`Decoder`]
//! turns whatever bytes arrived into messages and holds the partial frame
//! between reads. Nothing here opens a socket, spawns a process or allocates a
//! reader — the caller owns that loop and owns what to do with a [`FrameError`],
//! which per the honesty rule of ADR-014 is to report it and drop the
//! connection, never to keep reading a stream whose frames cannot be trusted.
//!
//! The terminator is `\r\n\r\n` as the protocol spells it; a header the decoder
//! does not need (`Content-Type`, anything unknown) is skipped without being
//! decoded, and the header name is matched case-insensitively.

use thiserror::Error;

/// The `\r\n\r\n` that ends the header block.
const HEADER_END: &[u8] = b"\r\n\r\n";

/// Header name of the body length, compared case-insensitively.
const CONTENT_LENGTH: &[u8] = b"content-length";

/// A frame the decoder cannot parse. Every variant consumes the bytes it
/// describes, so the next call makes progress instead of failing forever on the
/// same bytes.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FrameError {
    /// The header block ended without a `Content-Length`: the body length is
    /// unknown, so the message cannot be delimited.
    #[error("LSP frame has no Content-Length header")]
    MissingContentLength,

    /// A `Content-Length` whose value is not a number that fits a message.
    #[error("LSP frame has an unusable Content-Length: {0}")]
    MalformedContentLength(String),

    /// A body of the announced length that is not valid UTF-8 (JSON is UTF-8).
    #[error("LSP frame body is not valid UTF-8")]
    BodyNotUtf8,
}

/// The bytes of one framed message: header block, blank line, body.
pub fn encode(message: &str) -> Vec<u8> {
    let body = message.as_bytes();
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    let mut frame = Vec::with_capacity(header.len() + body.len());
    frame.extend_from_slice(header.as_bytes());
    frame.extend_from_slice(body);
    frame
}

/// Accumulates bytes and yields one message at a time.
#[derive(Debug, Default, Clone)]
pub struct Decoder {
    buffer: Vec<u8>,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Hand over the bytes of one read; they are kept until a whole frame is
    /// there.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// The next message in the buffer, `Ok(None)` while a frame is incomplete,
    /// or the error of a frame that violates the protocol.
    pub fn next_frame(&mut self) -> Result<Option<String>, FrameError> {
        let Some(header_end) = self.header_end() else {
            return Ok(None);
        };
        let length = match content_length(&self.buffer[..header_end]) {
            Ok(length) => length,
            Err(err) => {
                self.buffer.drain(..header_end + HEADER_END.len());
                return Err(err);
            }
        };
        let body_start = header_end + HEADER_END.len();
        let Some(body_end) = body_start.checked_add(length) else {
            self.buffer.drain(..body_start);
            return Err(FrameError::MalformedContentLength(length.to_string()));
        };
        if body_end > self.buffer.len() {
            return Ok(None);
        }
        let body: Vec<u8> = self.buffer[body_start..body_end].to_vec();
        self.buffer.drain(..body_end);
        String::from_utf8(body)
            .map(Some)
            .map_err(|_| FrameError::BodyNotUtf8)
    }

    fn header_end(&self) -> Option<usize> {
        self.buffer
            .windows(HEADER_END.len())
            .position(|window| window == HEADER_END)
    }
}

fn content_length(header: &[u8]) -> Result<usize, FrameError> {
    let mut length = None;
    for line in header.split(|byte| *byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let Some(colon) = line.iter().position(|byte| *byte == b':') else {
            continue;
        };
        if !line[..colon].eq_ignore_ascii_case(CONTENT_LENGTH) {
            continue;
        }
        let value = String::from_utf8_lossy(&line[colon + 1..]);
        let value = value.trim();
        length = Some(
            value
                .parse::<usize>()
                .map_err(|_| FrameError::MalformedContentLength(value.to_string()))?,
        );
    }
    length.ok_or(FrameError::MissingContentLength)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message() -> String {
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#.to_string()
    }

    fn frame_of(headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
        let mut frame = Vec::new();
        for (name, value) in headers {
            frame.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
        }
        frame.extend_from_slice(b"\r\n");
        frame.extend_from_slice(body);
        frame
    }

    #[test]
    fn encode_writes_the_length_of_the_body_in_bytes() {
        let message = message();
        let frame = encode(&message);
        let header = format!("Content-Length: {}\r\n\r\n", message.len());
        assert_eq!(&frame[..header.len()], header.as_bytes());
        assert_eq!(&frame[header.len()..], message.as_bytes());
    }

    #[test]
    fn a_whole_frame_decodes_back_to_the_message() {
        let message = message();
        let mut decoder = Decoder::new();
        decoder.push(&encode(&message));
        assert_eq!(decoder.next_frame().expect("decoded"), Some(message));
        assert_eq!(decoder.next_frame().expect("drained"), None);
    }

    #[test]
    fn a_frame_split_over_three_reads_is_reassembled() {
        let message = message();
        let frame = encode(&message);
        let (header, rest) = frame.split_at(12);
        let (body_head, body_tail) = rest.split_at(rest.len() - 8);

        let mut decoder = Decoder::new();
        decoder.push(header);
        assert_eq!(decoder.next_frame().expect("partial header"), None);
        decoder.push(body_head);
        assert_eq!(decoder.next_frame().expect("partial body"), None);
        decoder.push(body_tail);
        assert_eq!(decoder.next_frame().expect("complete"), Some(message));
        assert_eq!(decoder.next_frame().expect("buffer empty"), None);
    }

    #[test]
    fn unknown_headers_are_ignored() {
        let message = message();
        let length = message.len().to_string();
        let mut frame = frame_of(
            &[
                ("Content-Length", length.as_str()),
                ("Content-Type", "application/vscode-jsonrpc; charset=utf-8"),
            ],
            message.as_bytes(),
        );
        frame.extend_from_slice(&encode("ignored"));
        let mut decoder = Decoder::new();
        decoder.push(&frame);
        assert_eq!(decoder.next_frame().expect("first"), Some(message));
        assert_eq!(
            decoder.next_frame().expect("second"),
            Some("ignored".to_string())
        );
    }

    #[test]
    fn the_header_name_is_matched_in_any_capitalisation() {
        let message = message();
        let length = message.len().to_string();
        let frame = frame_of(&[("CONTENT-LENGTH", length.as_str())], message.as_bytes());
        let mut decoder = Decoder::new();
        decoder.push(&frame);
        assert_eq!(decoder.next_frame().expect("decoded"), Some(message));
    }

    #[test]
    fn a_frame_without_content_length_is_an_explicit_error() {
        let mut decoder = Decoder::new();
        decoder.push(b"Content-Type: application/json\r\n\r\n{\"jsonrpc\":\"2.0\"}");
        assert_eq!(
            decoder.next_frame().expect_err("no length to delimit with"),
            FrameError::MissingContentLength
        );
    }

    #[test]
    fn a_content_length_that_is_not_a_number_is_an_explicit_error() {
        let mut decoder = Decoder::new();
        decoder.push(b"Content-Length: many\r\n\r\nbody");
        assert_eq!(
            decoder.next_frame().expect_err("not a number"),
            FrameError::MalformedContentLength("many".to_string())
        );

        let mut decoder = Decoder::new();
        decoder.push(b"Content-Length: 18446744073709551615\r\n\r\nbody");
        assert_eq!(
            decoder.next_frame().expect_err("overflowing the buffer"),
            FrameError::MalformedContentLength("18446744073709551615".to_string())
        );
    }

    #[test]
    fn a_body_that_is_not_utf8_is_an_explicit_error_and_does_not_wedge_the_decoder() {
        let message = message();
        let mut frame = frame_of(&[("Content-Length", "4")], &[0xff, 0xfe, 0xfd, 0xfc]);
        frame.extend_from_slice(&encode(&message));

        let mut decoder = Decoder::new();
        decoder.push(&frame);
        assert_eq!(
            decoder.next_frame().expect_err("not utf-8"),
            FrameError::BodyNotUtf8
        );
        assert_eq!(
            decoder.next_frame().expect("stream continues"),
            Some(message)
        );
    }

    #[test]
    fn two_frames_in_one_buffer_come_out_in_order() {
        let first = message();
        let second = r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#.to_string();
        let mut buffer = encode(&first);
        buffer.extend_from_slice(&encode(&second));

        let mut decoder = Decoder::new();
        decoder.push(&buffer);
        assert_eq!(decoder.next_frame().expect("first"), Some(first));
        assert_eq!(decoder.next_frame().expect("second"), Some(second));
        assert_eq!(decoder.next_frame().expect("nothing left"), None);
    }
}
