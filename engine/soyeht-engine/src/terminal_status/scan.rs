//! Finds the status sequence (`ESC ] 7501 ; ... BEL`, or ended by `ESC \`) in what a terminal
//! prints, and reads the report in it (contract 05, section 3.1).
//!
//! It runs in the job that reads the output, with no lock. A read may cut a sequence at any byte,
//! so what is open at the end of a read is carried to the next. Everything else of the output is
//! passed over by looking for the next `ESC`. The 8-bit forms of the two ends (`0x9d`, `0x9c`) are
//! not read: in UTF-8 text those bytes are parts of other characters, and a harness that used them
//! would only show no state.

use super::reports::{Kind, Report, State};
use soyeht_protocol::limits;

const ESC: u8 = 0x1b;
pub(super) const BEL: u8 = 0x07;
/// The two characters that cancel a sequence.
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const INTRODUCER: &[u8] = b"\x1b]7501;";

/// The open sequence, from its `ESC` on; empty between sequences. It never holds
/// [`limits::STATUS_SEQUENCE_BYTES`].
#[derive(Clone, Default)]
pub(super) struct Scanner {
    held: Vec<u8>,
}

impl Scanner {
    /// Reads on, and gives `found` the body of each sequence that ends in `bytes`, with how many
    /// of `bytes` were read by its end.
    pub(super) fn feed(&mut self, bytes: &[u8], mut found: impl FnMut(&[u8], usize)) {
        let mut at = 0;
        while at < bytes.len() {
            if self.held.is_empty() {
                let Some(next) = bytes[at..].iter().position(|byte| *byte == ESC) else {
                    return;
                };
                self.held.push(ESC);
                at += next + 1;
                continue;
            }
            let byte = bytes[at];
            at += 1;
            if self.held.len() < INTRODUCER.len() {
                self.open(byte);
            } else if self.held.last() == Some(&ESC) {
                if byte == b'\\' {
                    found(&self.held[INTRODUCER.len()..self.held.len() - 1], at);
                    self.held.clear();
                } else {
                    // The `ESC` ended nothing: it starts another sequence.
                    self.held.clear();
                    self.held.push(ESC);
                    self.open(byte);
                }
            } else {
                match byte {
                    BEL => {
                        found(&self.held[INTRODUCER.len()..], at);
                        self.held.clear();
                    }
                    CAN | SUB => self.held.clear(),
                    _ => self.held.push(byte),
                }
                if self.held.len() >= limits::STATUS_SEQUENCE_BYTES {
                    self.held = Vec::new();
                }
            }
        }
    }

    /// One byte of the introducer, or of another sequence, which is let go.
    fn open(&mut self, byte: u8) {
        if INTRODUCER.get(self.held.len()) == Some(&byte) {
            self.held.push(byte);
        } else {
            self.held.clear();
            if byte == ESC {
                self.held.push(ESC);
            }
        }
    }
}

/// The report in the body of a sequence, or `None` when it holds none: no state or one not known,
/// or an id that is not one. A field that is not known is passed over, and so are `msg` and
/// `title`: they carry command lines and words of the conversation, so nothing of them is kept.
pub(super) fn report(body: &[u8]) -> Option<Report> {
    let (mut state, mut kind, mut app, mut id) = (None, None, None, "");
    for pair in body.split(|byte| *byte == b':') {
        let Some((key, value)) = std::str::from_utf8(pair)
            .ok()
            .and_then(|pair| pair.split_once('='))
        else {
            continue;
        };
        let value = value.trim();
        // A key told twice: the last one counts.
        match key.trim() {
            "state" => state = Some(value),
            "kind" => kind = Kind::told(value),
            "app" => app = is_name(value).then(|| value.to_owned()),
            "id" if is_id(value) => id = value,
            "id" => return None,
            _ => {}
        }
    }
    let state = match state? {
        "working" => State::Working,
        "blocked" => State::Blocked(kind),
        "idle" => State::Idle,
        "done" => State::Done,
        "error" => State::Error,
        "clear" => State::Clear,
        _ => return None,
    };
    Some(Report {
        id: id.to_owned(),
        app,
        state,
        at: 0,
    })
}

/// Whether `text` is the name of a program, or one part of an id.
fn is_name(text: &str) -> bool {
    (1..=limits::STATUS_NAME_BYTES).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.+-".contains(&byte))
}

fn is_id(text: &str) -> bool {
    text.len() <= limits::STATUS_ID_BYTES
        && text.split('/').count() <= limits::STATUS_ID_PARTS
        && text.split('/').all(is_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use limits::STATUS_SEQUENCE_BYTES as LONGEST;

    /// The bodies found in `reads`, one read after another.
    fn bodies<'a>(reads: impl IntoIterator<Item = &'a [u8]>) -> Vec<String> {
        let mut scanner = Scanner::default();
        let mut all = Vec::new();
        for read in reads {
            scanner.feed(read, |body, _| {
                all.push(String::from_utf8(body.to_vec()).unwrap());
            });
            assert!(scanner.held.len() < LONGEST);
        }
        all
    }

    /// The sequences the four programs were seen to write, with both ends, and what each says.
    /// The texts are stand-ins of the same shape.
    const SEEN: [(&[u8], &str, &str, State); 15] = [
        (
            b"\x1b]7501;state=idle:app=claude-code\x07",
            "",
            "claude-code",
            State::Idle,
        ),
        (
            b"\x1b]7501;state=blocked:app=claude-code:msg=ZGlhbG9nIG9wZW4=\x07",
            "",
            "claude-code",
            State::Blocked(None),
        ),
        (
            b"\x1b]7501;state=working:app=claude-code\x07",
            "",
            "claude-code",
            State::Working,
        ),
        (
            b"\x1b]7501;state=blocked:app=claude-code:kind=permission:msg=YXBwcm92ZQ==\x07",
            "",
            "claude-code",
            State::Blocked(Some(Kind::Permission)),
        ),
        (
            b"\x1b]7501;state=blocked:app=claude-code:kind=question:msg=YW5zd2Vy\x07",
            "",
            "claude-code",
            State::Blocked(Some(Kind::Question)),
        ),
        (
            b"\x1b]7501;state=done:app=claude-code\x07",
            "",
            "claude-code",
            State::Done,
        ),
        (b"\x1b]7501;state=clear\x07", "", "", State::Clear),
        (
            b"\x1b]7501;state=blocked:app=codex:kind=permission:id=startup/hooks\x1b\\",
            "startup/hooks",
            "codex",
            State::Blocked(Some(Kind::Permission)),
        ),
        (
            b"\x1b]7501;state=clear:id=startup/hooks\x1b\\",
            "startup/hooks",
            "",
            State::Clear,
        ),
        (
            b"\x1b]7501;state=working:app=codex\x1b\\",
            "",
            "codex",
            State::Working,
        ),
        (
            b"\x1b]7501;state=working:app=opencode:title=dGl0bGU=\x1b\\",
            "",
            "opencode",
            State::Working,
        ),
        (
            b"\x1b]7501;state=working:id=ses_1a:app=opencode:title=dGl0bGU=\x1b\\",
            "ses_1a",
            "opencode",
            State::Working,
        ),
        (
            b"\x1b]7501;state=blocked:kind=question:app=opencode:title=dGl0bGU=:msg=SW5wdXQ=\x1b\\",
            "",
            "opencode",
            State::Blocked(Some(Kind::Question)),
        ),
        (
            b"\x1b]7501;state=blocked:kind=auth:app=antigravity:msg=U2lnbiBpbg==\x07",
            "",
            "antigravity",
            State::Blocked(Some(Kind::Auth)),
        ),
        (
            b"\x1b]7501;state=done:app=antigravity:msg=cmVhZHk=\x07",
            "",
            "antigravity",
            State::Done,
        ),
    ];

    #[test]
    fn each_sequence_the_programs_write_is_read_whole_wherever_the_reads_cut_it() {
        for (sequence, id, app, state) in SEEN {
            // Among other output: a title, a device query, and the start of a like number.
            let stream = [
                b"x\x1b[c\x1b]0;t\x07\x1b]750;y\x07" as &[u8],
                sequence,
                b"$ ",
            ]
            .concat();
            let whole = bodies([stream.as_slice()]);
            assert_eq!(whole.len(), 1);
            for cut in 0..=stream.len() {
                assert_eq!(bodies([&stream[..cut], &stream[cut..]]), whole, "{cut}");
            }
            assert_eq!(bodies(stream.chunks(1)), whole);
            let told = report(whole[0].as_bytes()).unwrap();
            assert_eq!(told.id, id);
            assert_eq!(told.app.as_deref().unwrap_or(""), app);
            assert_eq!(told.state, state);
        }
    }

    #[test]
    fn a_sequence_that_is_cancelled_or_broken_off_is_dropped_and_the_next_is_found() {
        let query = b"\x1b]7501;?\x07" as &[u8];
        for broken in [
            b"\x1b]7501;state=idle\x18" as &[u8],
            b"\x1b]7501;state=idle\x1a",
            b"\x1b]7501;state=idle\x1b",
            b"\x1b]7501;state=idle\x1b[31m",
            b"\x1b]7501;state=idle\x1b\x1b",
            b"\x1b]75",
            b"\x1b",
        ] {
            assert_eq!(
                bodies([broken, b"te\x07\x1b\\", query]),
                ["?"],
                "{broken:?}"
            );
            assert_eq!(bodies([broken, query]), ["?"], "{broken:?}");
        }
        assert_eq!(bodies([b"\x1b]7501;state=idle", query]), ["?"]);
    }

    #[test]
    fn a_sequence_over_the_limit_is_dropped_and_one_at_it_is_read() {
        let of = |length: usize| {
            let body = vec![b'a'; length - INTRODUCER.len() - 1];
            [INTRODUCER, &body, b"\x07"].concat()
        };
        assert_eq!(bodies([of(LONGEST).as_slice()]).len(), 1);
        let over = [of(LONGEST + 1), b"\x1b]7501;?\x07".to_vec()].concat();
        assert_eq!(bodies([over.as_slice()]), ["?"]);
        let endless = vec![b'a'; 3 * LONGEST];
        assert_eq!(bodies([INTRODUCER, &endless, b"\x1b]7501;?\x07"]), ["?"]);
    }

    #[test]
    fn a_flood_is_read_whole_through_reads_of_any_size() {
        let mut stream = Vec::new();
        for number in 0..600 {
            stream.extend(vec![b'x'; 3001 + number * 7 % 1500]);
            let end: &[u8] = if number % 2 == 0 { b"\x07" } else { b"\x1b\\" };
            stream.extend(format!("\x1b]7501;state=working:progress={number}").bytes());
            stream.extend(end);
        }
        for size in [LONGEST - 1, 65_536] {
            let found = bodies(stream.chunks(size));
            assert_eq!(found.len(), 600);
            assert_eq!(found[599], "state=working:progress=599");
        }
    }

    #[test]
    fn what_is_not_known_is_passed_over_and_what_is_no_report_is_none() {
        let told = |body: &str| report(body.as_bytes());
        let read =
            told("state = working : app = codex :progress=3:novel=x:nonsense:=:kind=").unwrap();
        assert_eq!(
            (read.state, read.app.as_deref()),
            (State::Working, Some("codex"))
        );
        // The last of a key told twice, a kind and a name that are not known.
        let read = told("state=idle:state=blocked:kind=permission:kind=novel:app=a b").unwrap();
        assert_eq!((read.state, read.app), (State::Blocked(None), None));
        let long = format!("state=idle:id={}", "a/".repeat(8));
        for body in [
            "",
            "?",
            "?:states=idle",
            "state=",
            "state=novel",
            "app=codex:kind=permission",
            "state=idle:id=",
            "state=idle:id=a//b",
            "state=idle:id=a b",
            &long,
        ] {
            assert!(told(body).is_none(), "{body}");
        }
        assert!(report(b"state=idle:msg=\xff\xfe").is_some());
    }
}
