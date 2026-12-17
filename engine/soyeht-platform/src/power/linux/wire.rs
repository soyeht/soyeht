//! The part of the D-Bus wire format that one call to systemd-logind needs: a method call with
//! string arguments, and the replies to read. Everything here is pure, so the tests build and read
//! messages without a bus.
//!
//! A message is a 16-byte fixed header (byte order, type, flags, version, body length, serial and
//! the length of the header fields), the header fields (an array of `(byte, variant)`), padding to
//! 8 bytes and the body. Only little-endian messages are written, and only they are read: a bus
//! on a big-endian machine is not a case of this engine.

const LITTLE: u8 = b'l';
const METHOD_CALL: u8 = 1;
const METHOD_RETURN: u8 = 2;
const ERROR: u8 = 3;
const PROTOCOL: u8 = 1;
const FIXED: usize = 16;

const PATH: u8 = 1;
const INTERFACE: u8 = 2;
const MEMBER: u8 = 3;
const ERROR_NAME: u8 = 4;
const REPLY_SERIAL: u8 = 5;
const DESTINATION: u8 = 6;
const SIGNATURE: u8 = 8;
const UNIX_FDS: u8 = 9;

/// What a method call names.
pub(super) struct Call<'a> {
    pub(super) destination: &'a str,
    pub(super) path: &'a str,
    pub(super) interface: &'a str,
    pub(super) member: &'a str,
}

/// A value that is written with the alignment of the wire format.
#[derive(Default)]
pub(super) struct Out(Vec<u8>);

impl Out {
    fn align(&mut self, to: usize) {
        while !self.0.len().is_multiple_of(to) {
            self.0.push(0);
        }
    }

    fn byte(&mut self, value: u8) {
        self.0.push(value);
    }

    fn u32(&mut self, value: u32) {
        self.align(4);
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub(super) fn string(&mut self, text: &str) {
        self.align(4);
        self.u32(u32::try_from(text.len()).unwrap_or(u32::MAX));
        self.0.extend_from_slice(text.as_bytes());
        self.0.push(0);
    }

    fn signature(&mut self, text: &str) {
        self.byte(u8::try_from(text.len()).unwrap_or(u8::MAX));
        self.0.extend_from_slice(text.as_bytes());
        self.0.push(0);
    }

    /// One header field: `(code, variant)`.
    fn field(&mut self, code: u8, kind: u8, write: impl FnOnce(&mut Self)) {
        self.align(8);
        self.byte(code);
        self.signature(&char::from(kind).to_string());
        write(self);
    }
}

/// The body of `Inhibit(what, who, why, mode)`.
pub(super) fn inhibit_body(what: &str, who: &str, why: &str, mode: &str) -> Vec<u8> {
    let mut body = Out::default();
    for text in [what, who, why, mode] {
        body.string(text);
    }
    body.0
}

/// A method call that takes `signature` and `body`, and expects a reply.
pub(super) fn method_call(serial: u32, call: &Call<'_>, signature: &str, body: &[u8]) -> Vec<u8> {
    let mut out = Out::default();
    out.byte(LITTLE);
    out.byte(METHOD_CALL);
    out.byte(0);
    out.byte(PROTOCOL);
    out.u32(u32::try_from(body.len()).unwrap_or(u32::MAX));
    out.u32(serial);
    // The length of the fields, written once they are.
    out.u32(0);
    out.field(PATH, b'o', |out| out.string(call.path));
    out.field(INTERFACE, b's', |out| out.string(call.interface));
    out.field(MEMBER, b's', |out| out.string(call.member));
    out.field(DESTINATION, b's', |out| out.string(call.destination));
    if !signature.is_empty() {
        out.field(SIGNATURE, b'g', |out| out.signature(signature));
    }
    let fields = u32::try_from(out.0.len() - FIXED).unwrap_or(u32::MAX);
    out.0[12..16].copy_from_slice(&fields.to_le_bytes());
    out.align(8);
    out.0.extend_from_slice(body);
    out.0
}

/// What the bus said to one of the calls.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Answer {
    /// The call succeeded. `fds` is how many file descriptors travel with the message and
    /// `body` is the body, whose first four bytes are the index of the first one when `signature`
    /// is `h`.
    Return {
        signature: String,
        fds: u32,
        body: Vec<u8>,
    },
    /// The call failed with this error.
    Error(String),
}

/// A message that was read.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Message {
    Answer {
        to: u32,
        answer: Answer,
    },
    /// A signal, or a call to this connection: nothing this one waits for.
    Other,
}

/// Why a message could not be read.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Malformed {
    Truncated,
    NotLittleEndian,
    Invalid,
}

/// The size of the message that starts `bytes`, once the fixed header is there.
pub(super) fn length(bytes: &[u8]) -> Result<Option<usize>, Malformed> {
    if bytes.len() < FIXED {
        return Ok(None);
    }
    if bytes[0] != LITTLE {
        return Err(Malformed::NotLittleEndian);
    }
    let body = u32_at(bytes, 4)? as usize;
    let fields = u32_at(bytes, 12)? as usize;
    let header = FIXED.checked_add(fields).ok_or(Malformed::Invalid)?;
    let header = header.div_ceil(8) * 8;
    header.checked_add(body).map(Some).ok_or(Malformed::Invalid)
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, Malformed> {
    bytes
        .get(at..at + 4)
        .and_then(|part| <[u8; 4]>::try_from(part).ok())
        .map(u32::from_le_bytes)
        .ok_or(Malformed::Truncated)
}

/// Reads one whole message, which `length` said is all of `bytes`.
pub(super) fn read(bytes: &[u8]) -> Result<Message, Malformed> {
    let kind = *bytes.get(1).ok_or(Malformed::Truncated)?;
    let body_length = u32_at(bytes, 4)? as usize;
    let fields_length = u32_at(bytes, 12)? as usize;
    let fields = bytes
        .get(FIXED..FIXED + fields_length)
        .ok_or(Malformed::Truncated)?;
    let body_at = (FIXED + fields_length).div_ceil(8) * 8;
    let body = bytes
        .get(body_at..body_at + body_length)
        .ok_or(Malformed::Truncated)?;
    let found = Fields::read(fields)?;
    match (kind, found.reply_serial) {
        (METHOD_RETURN, Some(to)) => Ok(Message::Answer {
            to,
            answer: Answer::Return {
                signature: found.signature,
                fds: found.fds,
                body: body.to_vec(),
            },
        }),
        (ERROR, Some(to)) => Ok(Message::Answer {
            to,
            answer: Answer::Error(found.error),
        }),
        _ => Ok(Message::Other),
    }
}

#[derive(Default)]
struct Fields {
    reply_serial: Option<u32>,
    error: String,
    signature: String,
    fds: u32,
}

impl Fields {
    /// Reads the header fields that follow the fixed header, which begin at offset 16 of the
    /// message and so keep its alignment.
    fn read(fields: &[u8]) -> Result<Self, Malformed> {
        let mut found = Self::default();
        let mut at = 0usize;
        while at < fields.len() {
            at = at.div_ceil(8) * 8;
            if at >= fields.len() {
                break;
            }
            let code = fields[at];
            at += 1;
            let signature_length = usize::from(*fields.get(at).ok_or(Malformed::Truncated)?);
            let kind = *fields.get(at + 1).ok_or(Malformed::Truncated)?;
            if signature_length != 1 || *fields.get(at + 2).ok_or(Malformed::Truncated)? != 0 {
                return Err(Malformed::Invalid);
            }
            at += 3;
            match kind {
                b'u' => {
                    at = at.div_ceil(4) * 4;
                    let value = u32_at(fields, at)?;
                    at += 4;
                    match code {
                        REPLY_SERIAL => found.reply_serial = Some(value),
                        UNIX_FDS => found.fds = value,
                        _ => (),
                    }
                }
                b's' | b'o' => {
                    at = at.div_ceil(4) * 4;
                    let size = u32_at(fields, at)? as usize;
                    let text = fields
                        .get(at + 4..at + 4 + size)
                        .ok_or(Malformed::Truncated)?;
                    at += 4 + size + 1;
                    let text = String::from_utf8_lossy(text).into_owned();
                    if code == ERROR_NAME {
                        found.error = text;
                    }
                }
                b'g' => {
                    let size = usize::from(*fields.get(at).ok_or(Malformed::Truncated)?);
                    let text = fields
                        .get(at + 1..at + 1 + size)
                        .ok_or(Malformed::Truncated)?;
                    at += 1 + size + 1;
                    if code == SIGNATURE {
                        found.signature = String::from_utf8_lossy(text).into_owned();
                    }
                }
                _ => return Err(Malformed::Invalid),
            }
        }
        Ok(found)
    }
}

/// The index of the file descriptor a reply of signature `h` carries.
pub(super) fn fd_index(body: &[u8]) -> Option<u32> {
    // ignored: a body too short for an index has none, which is what `None` says
    u32_at(body, 0).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOGIND: Call<'static> = Call {
        destination: "org.freedesktop.login1",
        path: "/org/freedesktop/login1",
        interface: "org.freedesktop.login1.Manager",
        member: "Inhibit",
    };

    #[test]
    fn a_call_is_aligned_and_its_length_is_what_the_header_says() {
        let body = inhibit_body("sleep:idle", "Soyeht", "agents are working", "block");
        let message = method_call(2, &LOGIND, "ssss", &body);
        assert_eq!(&message[..4], &[b'l', 1, 0, 1]);
        assert_eq!(message.len() % 8, body.len() % 8);
        assert_eq!(length(&message), Ok(Some(message.len())));
        // The body begins on an 8-byte boundary, right after the fields.
        let fields = u32_at(&message, 12).unwrap() as usize;
        let body_at = (16 + fields).div_ceil(8) * 8;
        assert_eq!(&message[body_at..], &body[..]);
        assert_eq!(u32_at(&message, 8), Ok(2));
        // Four strings: each a length, the text and a NUL, aligned to four.
        assert_eq!(u32_at(&body, 0), Ok(10));
        assert_eq!(&body[4..14], b"sleep:idle");
        assert_eq!(body[14], 0);
        assert_eq!(u32_at(&body, 16), Ok(6));
    }

    #[test]
    fn a_call_names_its_destination_member_and_signature_in_fields_that_read_back() {
        let message = method_call(7, &LOGIND, "ssss", &inhibit_body("a", "b", "c", "d"));
        let fields_length = u32_at(&message, 12).unwrap() as usize;
        let text = String::from_utf8_lossy(&message[16..16 + fields_length]).into_owned();
        for expected in [
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "Inhibit",
            "org.freedesktop.login1",
            "ssss",
        ] {
            assert!(text.contains(expected), "{expected}");
        }
        // It is a call, not an answer, so it is not one this connection waits for.
        assert_eq!(read(&message), Ok(Message::Other));
    }

    /// A reply as systemd-logind sends it: the reply serial, the signature `h`, one descriptor and
    /// the index 0.
    fn reply(kind: u8, fields: &[(u8, u8, &[u8])], body: &[u8]) -> Vec<u8> {
        let mut out = Out::default();
        out.byte(LITTLE);
        out.byte(kind);
        out.byte(0);
        out.byte(PROTOCOL);
        out.u32(body.len() as u32);
        out.u32(9);
        out.u32(0);
        for (code, type_code, value) in fields {
            out.field(*code, *type_code, |out| match type_code {
                b'u' => out.u32(u32::from_le_bytes((*value).try_into().unwrap())),
                b'g' => out.signature(std::str::from_utf8(value).unwrap()),
                _ => out.string(std::str::from_utf8(value).unwrap()),
            });
        }
        let length = (out.0.len() - FIXED) as u32;
        out.0[12..16].copy_from_slice(&length.to_le_bytes());
        out.align(8);
        out.0.extend_from_slice(body);
        out.0
    }

    #[test]
    fn a_reply_with_a_descriptor_is_read() {
        let message = reply(
            METHOD_RETURN,
            &[
                (REPLY_SERIAL, b'u', &2u32.to_le_bytes()),
                (SIGNATURE, b'g', b"h"),
                (UNIX_FDS, b'u', &1u32.to_le_bytes()),
                (7, b's', b":1.42"),
            ],
            &0u32.to_le_bytes(),
        );
        assert_eq!(length(&message), Ok(Some(message.len())));
        let Ok(Message::Answer { to, answer }) = read(&message) else {
            panic!("not an answer");
        };
        assert_eq!(to, 2);
        let Answer::Return {
            signature,
            fds,
            body,
        } = answer
        else {
            panic!("not a return");
        };
        assert_eq!((signature.as_str(), fds), ("h", 1));
        assert_eq!(fd_index(&body), Some(0));
    }

    #[test]
    fn an_error_reply_names_its_error() {
        let message = reply(
            ERROR,
            &[
                (REPLY_SERIAL, b'u', &2u32.to_le_bytes()),
                (ERROR_NAME, b's', b"org.freedesktop.DBus.Error.AccessDenied"),
            ],
            &[],
        );
        assert_eq!(
            read(&message),
            Ok(Message::Answer {
                to: 2,
                answer: Answer::Error("org.freedesktop.DBus.Error.AccessDenied".into())
            })
        );
    }

    #[test]
    fn a_signal_is_not_an_answer() {
        let message = reply(4, &[(PATH, b'o', b"/org/freedesktop/DBus")], &[]);
        assert_eq!(read(&message), Ok(Message::Other));
    }

    #[test]
    fn a_short_or_foreign_message_is_not_taken_for_a_whole_one() {
        let message = method_call(1, &LOGIND, "", &[]);
        assert_eq!(length(&message[..10]), Ok(None));
        assert_eq!(read(&message[..20]), Err(Malformed::Truncated));
        let mut big = message.clone();
        big[0] = b'B';
        assert_eq!(length(&big), Err(Malformed::NotLittleEndian));
        // A body longer than the message that carries it.
        let mut lying = message;
        lying[4..8].copy_from_slice(&1000u32.to_le_bytes());
        assert_eq!(read(&lying), Err(Malformed::Truncated));
    }
}
