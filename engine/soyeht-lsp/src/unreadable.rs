//! A message of a server that is too long to hold or is no JSON is passed over, and only itself is
//! lost. When it was the answer to a request, that request must fail: the number of the request is
//! looked for in the bytes as they pass, wherever in the message it stands.

use serde::{Deserialize, Serialize};

/// The longest name of a member that is of interest here.
const NAME_BYTES: usize = "method".len();

/// Looks for the `id` of an answer in the bytes of one message.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct AnswerId {
    depth: u32,
    in_text: bool,
    escaped: bool,
    /// The last text at the top level, cut just past the names of interest.
    name: Vec<u8>,
    in_id: bool,
    id: Option<u64>,
    /// It is a request or a notification of the server, whose number is not one of ours.
    asks: bool,
}

impl AnswerId {
    pub(crate) fn read(&mut self, bytes: &[u8]) {
        for byte in bytes {
            if self.in_text {
                self.read_text(*byte);
                continue;
            }
            match byte {
                b'"' => {
                    self.in_text = true;
                    if self.depth == 1 {
                        self.name.clear();
                    }
                }
                b'{' | b'[' => self.depth = self.depth.saturating_add(1),
                b'}' | b']' => self.depth = self.depth.saturating_sub(1),
                b':' if self.depth == 1 => {
                    self.in_id = self.name == b"id";
                    self.asks |= self.name == b"method";
                }
                b',' if self.depth == 1 => self.in_id = false,
                b'0'..=b'9' if self.in_id && self.depth == 1 => {
                    let digit = u64::from(byte - b'0');
                    let id = self.id.unwrap_or(0).saturating_mul(10);
                    self.id = Some(id.saturating_add(digit));
                }
                _ => {}
            }
        }
    }

    fn read_text(&mut self, byte: u8) {
        match byte {
            _ if self.escaped => self.escaped = false,
            b'\\' => self.escaped = true,
            b'"' => {
                self.in_text = false;
                return;
            }
            _ => {}
        }
        if self.depth == 1 && self.name.len() <= NAME_BYTES {
            self.name.push(byte);
        }
    }

    /// The number of the request the message answers, when it is an answer.
    pub(crate) fn found(&self) -> Option<u64> {
        self.id.filter(|_| !self.asks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(message: &str) -> Option<u64> {
        let mut whole = AnswerId::default();
        whole.read(message.as_bytes());
        // The same when it comes one byte at a time, with the reader stored in between.
        let mut parts = AnswerId::default();
        for byte in message.as_bytes() {
            parts.read(&[*byte]);
            let stored = serde_json::to_string(&parts).unwrap();
            parts = serde_json::from_str(&stored).unwrap();
        }
        assert_eq!(whole, parts, "{message}");
        whole.found()
    }

    #[test]
    fn the_number_of_an_answer_is_found_wherever_it_stands() {
        for message in [
            r#"{"jsonrpc":"2.0","id":17,"result":[{"id":3}]}"#,
            r#"{"result":{"id":3,"text":"\"id\":4}"},"id" : 17}"#,
            r#"{"id":17,"result":[oops"#,
            r#"{"kind":"id","id":17,"result":null}"#,
        ] {
            assert_eq!(found(message), Some(17), "{message}");
        }
    }

    #[test]
    fn a_message_that_answers_nothing_has_no_number() {
        for message in [
            r#"{"id":17,"method":"workspace/configuration","params":{}}"#,
            r#"{"method":"window/logMessage","params":{"id":3}}"#,
            r#"{"id":null,"error":{"code":1}}"#,
            r#"[{"id":17}]"#,
            "",
        ] {
            assert_eq!(found(message), None, "{message}");
        }
    }
}
