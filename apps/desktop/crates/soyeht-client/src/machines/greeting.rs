//! Where the bridge's greeting is in what an `ssh` writes (contract 22, section 4.4). A login
//! may print before the bridge starts, so the client reads lines until the greeting and every
//! byte after it is a frame. The cases are `contracts/vectors/ssh-route.json`.

use soyeht_protocol::client_policy::{CAPS_BRIDGE_PREAMBLE_BYTES, REMOTE_BRIDGE_GREETING};

/// The longest line that can still be the greeting or a later version's: the greeting's own
/// text, a version number, and a carriage return. A longer line is login text, counted but not
/// kept.
const KEPT_LINE_BYTES: usize = 64;
/// What a later version's greeting starts with: the text of this one without its number.
const GREETING_PREFIX: &str = "soyeht-connect ";

/// What the bytes read so far say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Greeting {
    /// No greeting yet: read more.
    Waiting,
    /// The greeting: every byte of `frames` and after it is a frame of the engine's stream.
    Bridge { frames: Vec<u8> },
    /// A bridge of a later version.
    Version,
    /// More than the preamble allows came before a greeting: not a bridge.
    NotSoyeht,
}

/// Reads the preamble of a route, a chunk at a time.
#[derive(Debug, Default)]
pub struct Preamble {
    /// The line being read, while it can still be a greeting.
    line: Vec<u8>,
    /// The line being read is longer than a greeting can be: it is counted and dropped.
    overlong: bool,
    /// Bytes of the lines dropped, each with its line feed, and of the unfinished one once it is
    /// longer than a greeting can be.
    dropped: usize,
}

impl Preamble {
    /// Takes the next `chunk` of standard output and says what the bytes read so far mean.
    /// Once the answer is not [`Greeting::Waiting`] the reader is finished.
    pub fn read(&mut self, chunk: &[u8]) -> Greeting {
        for (index, byte) in chunk.iter().enumerate() {
            if *byte == b'\n' {
                let line = std::mem::take(&mut self.line);
                let kept = !std::mem::take(&mut self.overlong);
                if kept && let Some(found) = self.recognise(&line, chunk, index) {
                    return found;
                }
                self.dropped += line.len() + 1;
            } else if self.overlong {
                self.dropped += 1;
            } else if self.line.len() == KEPT_LINE_BYTES {
                // Too long to be a greeting from here on: what was kept is counted now.
                self.overlong = true;
                self.dropped += self.line.len() + 1;
                self.line.clear();
            } else {
                self.line.push(*byte);
            }
            if self.dropped > CAPS_BRIDGE_PREAMBLE_BYTES {
                return Greeting::NotSoyeht;
            }
        }
        Greeting::Waiting
    }

    /// The meaning of a whole `line`, whose line feed is `chunk[index]`: the greeting, a later
    /// version's, or none (the line is login text).
    fn recognise(&self, line: &[u8], chunk: &[u8], index: usize) -> Option<Greeting> {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line == REMOTE_BRIDGE_GREETING.as_bytes() {
            return Some(Greeting::Bridge {
                frames: chunk[index + 1..].to_vec(),
            });
        }
        let number = line.strip_prefix(GREETING_PREFIX.as_bytes())?;
        // A number as the bridge writes one: digits, with no leading zero.
        let written = !number.is_empty()
            && number.iter().all(u8::is_ascii_digit)
            && (number == b"0" || number[0] != b'0');
        written.then_some(Greeting::Version)
    }
}
