use crate::{Error, Result, unreadable::AnswerId};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use soyeht_protocol::limits;

/// The longest text of a document a server is told.
pub const DOCUMENT_BYTES: usize = limits::JSON_BYTES;
/// The longest message to a server: a text in which every byte is escaped as `\u00XX`, and the rest.
const OUTGOING_BYTES: usize = DOCUMENT_BYTES * 6 + HEADER_BYTES;
const HEADER_BYTES: usize = 8192;
const SEPARATOR: &[u8] = b"\r\n\r\n";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Decoder {
    #[serde(with = "base64_bytes")]
    bytes: Vec<u8>,
    body_len: Option<usize>,
    /// The message too long to hold that is passing.
    #[serde(default)]
    skipped: Option<Skipped>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Skipped {
    /// The bytes of it still to come.
    left: usize,
    answers: AnswerId,
}

/// The longest message that is passed over. A length above it is taken for a broken header: waiting
/// for its end would swallow everything the server says after it.
const PASSED_OVER_BYTES: usize = 64 * limits::JSON_BYTES;

/// One message of a server.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Value(Value),
    /// It was longer than `limits::JSON_BYTES`, or no JSON, and is gone.
    Unreadable {
        /// The request it answers, when it is an answer.
        answers: Option<u64>,
        kind: &'static str,
    },
}

mod base64_bytes {
    use super::*;
    use serde::{Deserializer, Serializer, de::Error as _};

    pub fn serialize<S>(bytes: &[u8], serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> std::result::Result<Vec<u8>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let encoded = String::deserialize(deserializer)?;
        STANDARD.decode(encoded).map_err(D::Error::custom)
    }
}

impl Decoder {
    /// The messages that are whole with `chunk`. It fails only when the start of the next message
    /// cannot be found any more, or not in reasonable time; a message that cannot be read is told as such.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<Message>> {
        self.bytes.extend_from_slice(chunk);
        let mut messages = Vec::new();
        loop {
            if let Some(skipped) = &mut self.skipped {
                let passing = skipped.left.min(self.bytes.len());
                skipped.answers.read(&self.bytes[..passing]);
                skipped.left -= passing;
                self.bytes.drain(..passing);
                if skipped.left > 0 {
                    break;
                }
                messages.push(Message::Unreadable {
                    answers: skipped.answers.found(),
                    kind: "too_large",
                });
                self.skipped = None;
            }
            if self.body_len.is_none() {
                let Some(end) = find(&self.bytes, SEPARATOR) else {
                    if self.bytes.len() > HEADER_BYTES {
                        return Err(Error::HeaderTooLarge);
                    }
                    break;
                };
                if end > HEADER_BYTES {
                    return Err(Error::HeaderTooLarge);
                }
                let length = content_length(&self.bytes[..end])?;
                self.bytes.drain(..end + SEPARATOR.len());
                if length > PASSED_OVER_BYTES {
                    return Err(Error::MessageTooLarge);
                }
                if length > limits::JSON_BYTES {
                    self.skipped = Some(Skipped {
                        left: length,
                        answers: AnswerId::default(),
                    });
                    continue;
                }
                self.body_len = Some(length);
            }
            let Some(length) = self.body_len else { break };
            if self.bytes.len() < length {
                break;
            }
            let body: Vec<u8> = self.bytes.drain(..length).collect();
            self.body_len = None;
            messages.push(message(&body));
        }
        Ok(messages)
    }
}

fn message(body: &[u8]) -> Message {
    if let Ok(value) = serde_json::from_slice(body) {
        return Message::Value(value);
    }
    let mut answers = AnswerId::default();
    answers.read(body);
    Message::Unreadable {
        answers: answers.found(),
        kind: "invalid_json",
    }
}

pub fn encode(value: &Value) -> Result<Vec<u8>> {
    let body = serde_json::to_vec(value)?;
    if body.len() > OUTGOING_BYTES {
        return Err(Error::MessageTooLarge);
    }
    let mut message = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    message.extend(body);
    Ok(message)
}

fn content_length(header: &[u8]) -> Result<usize> {
    let header = std::str::from_utf8(header).map_err(|_| Error::InvalidHeader)?;
    let mut result = None;
    for line in header.split("\r\n") {
        let Some((name, value)) = line.split_once(':') else {
            return Err(Error::InvalidHeader);
        };
        if name.eq_ignore_ascii_case("Content-Length") {
            if result.is_some() {
                return Err(Error::DuplicateContentLength);
            }
            let length = value.trim().parse::<usize>();
            result = Some(length.map_err(|_| Error::InvalidHeader)?);
        }
    }
    result.ok_or(Error::MissingContentLength)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fragmented_and_concatenated_frames_decode_exactly() {
        let first = encode(&json!({"jsonrpc":"2.0","id":1,"result":{}})).unwrap();
        let second = encode(&json!({"jsonrpc":"2.0","method":"initialized"})).unwrap();
        let split = first.len() - 3;
        let mut decoder = Decoder::default();
        assert!(decoder.push(&first[..split]).unwrap().is_empty());
        let mut tail = first[split..].to_vec();
        tail.extend(second);
        let values = decoder.push(&tail).unwrap();
        assert_eq!(
            values,
            [
                Message::Value(json!({"jsonrpc":"2.0","id":1,"result":{}})),
                Message::Value(json!({"jsonrpc":"2.0","method":"initialized"})),
            ]
        );
    }

    #[test]
    fn a_header_with_no_length_or_two_fails_closed() {
        for bytes in [
            b"Other: 1\r\n\r\n{}".as_slice(),
            b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}".as_slice(),
        ] {
            assert!(Decoder::default().push(bytes).is_err());
        }
    }

    #[test]
    fn a_partial_frame_survives_compact_checkpoint_serialization() {
        let message = encode(&json!({"jsonrpc":"2.0","id":1,"result":{"text":"å"}})).unwrap();
        let split = message.len() - 2;
        let mut decoder = Decoder::default();
        assert!(decoder.push(&message[..split]).unwrap().is_empty());
        let checkpoint = serde_json::to_string(&decoder).unwrap();
        assert!(!checkpoint.contains("[67,111,110"));
        let mut restored: Decoder = serde_json::from_str(&checkpoint).unwrap();
        let values = restored.push(&message[split..]).unwrap();
        assert_eq!(
            values,
            [Message::Value(
                json!({"jsonrpc":"2.0","id":1,"result":{"text":"å"}})
            )]
        );
    }

    fn frame(body: &str) -> Vec<u8> {
        format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    }

    #[test]
    fn a_message_that_is_too_long_or_no_json_is_passed_over_and_the_next_is_read() {
        let next = json!({"jsonrpc":"2.0","id":8,"result":null});
        let long = "x".repeat(limits::JSON_BYTES);
        for (body, answers, kind) in [
            (
                format!(r#"{{"jsonrpc":"2.0","result":"{long}","id":7}}"#),
                Some(7),
                "too_large",
            ),
            (r#"{"id":7,"result":}"#.into(), Some(7), "invalid_json"),
            ("no json".into(), None, "invalid_json"),
        ] {
            let mut bytes = frame(&body);
            bytes.extend(encode(&next).unwrap());
            let mut decoder = Decoder::default();
            let mut read = Vec::new();
            for chunk in bytes.chunks(60_001) {
                read.extend(decoder.push(chunk).unwrap());
                // It is stored after each read, and does not grow with what passes.
                let stored = serde_json::to_string(&decoder).unwrap();
                assert!(stored.len() < 100_000, "{} bytes", stored.len());
                decoder = serde_json::from_str(&stored).unwrap();
            }
            let unreadable = Message::Unreadable { answers, kind };
            assert_eq!(read, [unreadable, Message::Value(next.clone())]);
        }
    }

    #[test]
    fn a_length_no_message_has_fails_and_does_not_swallow_what_follows() {
        let header = |length: usize| format!("Content-Length: {length}\r\n\r\n");
        for (length, read) in [(PASSED_OVER_BYTES, true), (PASSED_OVER_BYTES + 1, false)] {
            let pushed = Decoder::default().push(header(length).as_bytes());
            assert_eq!(pushed.is_ok(), read, "{length}: {pushed:?}");
        }
    }

    #[test]
    fn a_long_message_is_read_when_the_next_ones_come_with_its_end() {
        let first = json!({"text":"x".repeat(limits::JSON_BYTES - 100)});
        let mut bytes = encode(&first).unwrap();
        bytes.extend(encode(&json!({"text":"y".repeat(20_000)})).unwrap());
        let mut decoder = Decoder::default();
        let (most, end) = bytes.split_at(limits::JSON_BYTES - 200);
        assert_eq!(decoder.push(most).unwrap(), []);
        let read = decoder.push(end).unwrap();
        assert_eq!((read.len(), &read[0]), (2, &Message::Value(first)));
    }
}
