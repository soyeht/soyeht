//! Scans terminal output for persistent modes (alternate screen, mouse, bracketed paste, keypad
//! and cursor keys) so a tail replay that starts past the beginning can restore them.

use super::Screen;
use soyeht_store::segments::{Log, Modes, Record, SharedRecord};

const ESC: u8 = 0x1b;
/// Longest partial escape sequence kept across record boundaries.
const MAX_PENDING: usize = 64;

const ALT_SCREEN: u16 = 1 << 0;
const KEYPAD: u16 = 1 << 11;

/// DEC private modes tracked individually, in the order a replay prelude emits them.
const DEC_MODES: &[(u16, u16)] = &[
    (1, 1 << 1),
    (9, 1 << 2),
    (1000, 1 << 3),
    (1002, 1 << 4),
    (1003, 1 << 5),
    (1004, 1 << 6),
    (1005, 1 << 7),
    (1006, 1 << 8),
    (1015, 1 << 9),
    (2004, 1 << 10),
];

/// What the mouse reports, and how. Of each, a terminal has the one that was switched on last.
const ONE_OF: [&[u16]; 2] = [&[9, 1000, 1002, 1003], &[1005, 1006, 1015]];

/// Tracks the active terminal mode bitmask across records, keeping any sequence split at a record
/// boundary for the next record.
pub(super) struct Scanner {
    set: u16,
    pending: [u8; MAX_PENDING],
    len: u8,
}

impl Scanner {
    pub(super) fn new(set: u16) -> Self {
        Self {
            set,
            pending: [0; MAX_PENDING],
            len: 0,
        }
    }

    pub(super) fn from_log(log: &Log) -> Self {
        let active = log
            .modes_since(log.next_offset())
            .last()
            .map_or(0, |modes| modes.set);
        Self::new(active)
    }

    pub(super) fn observe(&mut self, record: &SharedRecord, log: &mut Log) {
        match record {
            Record::Data { offset, bytes } => {
                self.scan(*offset, bytes, |modes| {
                    log.note_modes(modes);
                });
            }
            Record::Gap { .. } => self.len = 0,
        }
    }

    /// Scans `bytes` written at `offset` and calls `note` whenever a completed sequence changes the
    /// active mode set, from the last byte of that sequence on: a byte that is output already, so
    /// the write that has it takes the note along.
    pub(super) fn scan(&mut self, offset: u64, bytes: &[u8], mut note: impl FnMut(Modes)) {
        let mut i = 0;
        while i < bytes.len() {
            if self.len == 0 {
                let Some(pos) = bytes[i..].iter().position(|&b| b == ESC) else {
                    return;
                };
                i += pos + 1;
                self.pending[0] = ESC;
                self.len = 1;
                continue;
            }
            let b = bytes[i];
            i += 1;
            if let Some(next_set) = self.feed(b)
                && next_set != self.set
            {
                self.set = next_set;
                note(Modes {
                    from: offset + i as u64 - 1,
                    set: next_set,
                });
            }
        }
    }

    fn feed(&mut self, b: u8) -> Option<u16> {
        let len = self.len as usize;
        match len {
            1 => match b {
                b'=' => {
                    self.len = 0;
                    Some(self.set | KEYPAD)
                }
                b'>' => {
                    self.len = 0;
                    Some(self.set & !KEYPAD)
                }
                b'c' => {
                    self.len = 0;
                    Some(0)
                }
                b'[' => {
                    self.push(b);
                    None
                }
                ESC => None,
                _ => {
                    self.len = 0;
                    None
                }
            },
            2 => match b {
                b'?' | b'!' => {
                    self.push(b);
                    None
                }
                ESC => {
                    self.len = 1;
                    None
                }
                _ => {
                    self.len = 0;
                    None
                }
            },
            3 if self.pending[2] == b'!' => {
                self.len = if b == ESC { 1 } else { 0 };
                // A soft reset leaves the screen and the mouse as they are.
                (b == b'p').then_some(self.set & !(KEYPAD | mode_bit(1)))
            }
            _ => match b {
                b'0'..=b'9' | b';' => {
                    if len < MAX_PENDING {
                        self.push(b);
                    } else {
                        self.len = 0;
                    }
                    None
                }
                b'h' | b'l' => {
                    self.len = 0;
                    Some(switched(self.set, &self.pending[3..len], b == b'h'))
                }
                ESC => {
                    self.len = 1;
                    None
                }
                _ => {
                    self.len = 0;
                    None
                }
            },
        }
    }

    fn push(&mut self, b: u8) {
        self.pending[self.len as usize] = b;
        self.len += 1;
    }
}

impl Screen {
    /// Whether the program had the alternate screen at `from`, on which it draws all there is to
    /// see, and may have drawn a part of it before.
    pub(crate) fn alternate_at(&self, from: u64) -> bool {
        self.modes_at(from) & ALT_SCREEN != 0
    }

    /// The bytes that restore the terminal modes in force at `from`, if any.
    pub(crate) fn mode_prelude(&self, from: u64) -> Option<Vec<u8>> {
        prelude(self.modes_at(from))
    }

    fn modes_at(&self, from: u64) -> u16 {
        self.log()
            .and_then(|log| log.modes_since(from).into_iter().next())
            .filter(|modes| modes.from == from)
            .map_or(0, |modes| modes.set)
    }
}

/// The bytes that switch on every mode in `set`, or `None` when none is on.
pub(crate) fn prelude(set: u16) -> Option<Vec<u8>> {
    if set == 0 {
        return None;
    }
    let mut bytes = Vec::new();
    if set & ALT_SCREEN != 0 {
        bytes.extend_from_slice(b"\x1b[?1049h");
    }
    for &(code, bit) in DEC_MODES {
        if set & bit != 0 {
            bytes.extend_from_slice(format!("\x1b[?{code}h").as_bytes());
        }
    }
    if set & KEYPAD != 0 {
        bytes.extend_from_slice(b"\x1b=");
    }
    (!bytes.is_empty()).then_some(bytes)
}

/// `set` after the modes of `params` were switched `on` or off, one after the other.
fn switched(mut set: u16, params: &[u8], on: bool) -> u16 {
    for number in params.split(|&b| b == b';').filter_map(parse_u16) {
        if on {
            let others = ONE_OF.iter().filter(|group| group.contains(&number));
            for other in others.copied().flatten() {
                set &= !mode_bit(*other);
            }
            set |= mode_bit(number);
        } else {
            set &= !mode_bit(number);
        }
    }
    set
}

fn parse_u16(digits: &[u8]) -> Option<u16> {
    if digits.is_empty() {
        return None;
    }
    let mut value: u16 = 0;
    for &digit in digits {
        value = value
            .checked_mul(10)?
            .checked_add(u16::from(digit - b'0'))?;
    }
    Some(value)
}

fn mode_bit(number: u16) -> u16 {
    match number {
        47 | 1047 | 1049 => ALT_SCREEN,
        _ => DEC_MODES
            .iter()
            .find_map(|&(code, bit)| (code == number).then_some(bit))
            .unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan_all(bytes: &[u8]) -> (u16, Vec<Modes>) {
        let mut scanner = Scanner::new(0);
        let mut noted = Vec::new();
        scanner.scan(0, bytes, |modes| noted.push(modes));
        (scanner.set, noted)
    }

    #[test]
    fn table_of_outputs_and_resulting_mode_sets() {
        let cases: &[(&[u8], u16)] = &[
            (b"plain text without escapes", 0),
            (b"\x1b[?47h", ALT_SCREEN),
            (b"\x1b[?1047h", ALT_SCREEN),
            (b"\x1b[?1049h", ALT_SCREEN),
            (b"\x1b[?1049h\x1b[?47l", 0),
            (b"\x1b[?1h", mode_bit(1)),
            (b"\x1b[?9h\x1b[?1000h\x1b[?1002h\x1b[?1003h", mode_bit(1003)),
            (
                b"\x1b[?1003h\x1b[?1000h\x1b[?1006h\x1b[?1000l",
                mode_bit(1006),
            ),
            (
                b"\x1b[?1004;1005;1006;1015;2004h",
                mode_bit(1004) | mode_bit(1015) | mode_bit(2004),
            ),
            (
                b"\x1b[?1049;1000;1006;2004h\x1b[?1000;2004l",
                ALT_SCREEN | mode_bit(1006),
            ),
            (b"\x1b=", KEYPAD),
            (b"\x1b=\x1b>", 0),
            (b"\x1b[?1049h\x1b=\x1bc", 0),
            (b"\x1b[?1049;1h\x1b=\x1b[!p", ALT_SCREEN),
        ];
        for &(input, expected) in cases {
            let (set, _) = scan_all(input);
            assert_eq!(set, expected, "input={input:?}");
        }

        // Ignored modes (cursor visibility 25 and synchronized output 2026) note nothing.
        let (set, noted) = scan_all(b"\x1b[?25l\x1b[?2026hhello\x1b[?2026l\x1b[?25h");
        assert_eq!(set, 0);
        assert!(noted.is_empty());

        // Prelude emits alternate screen first, then CSI ?Nh modes, then keypad.
        let all = ALT_SCREEN | mode_bit(1000) | mode_bit(2004) | KEYPAD;
        assert_eq!(
            prelude(all).as_deref(),
            Some(&b"\x1b[?1049h\x1b[?1000h\x1b[?2004h\x1b="[..])
        );
        assert_eq!(prelude(0), None);
    }

    #[test]
    fn sequences_cut_at_every_byte_between_two_records() {
        let cases: &[(&[u8], u16, u16)] = &[
            (
                b"\x1b[?1049;1006;2004h",
                0,
                ALT_SCREEN | mode_bit(1006) | mode_bit(2004),
            ),
            (b"\x1b=", 0, KEYPAD),
            (b"\x1b>", KEYPAD, 0),
            (b"\x1bc", ALT_SCREEN | KEYPAD, 0),
            (b"\x1b[!p", ALT_SCREEN | KEYPAD, ALT_SCREEN),
        ];
        for &(seq, start, expected) in cases {
            for split in 1..seq.len() {
                let mut scanner = Scanner::new(start);
                let mut noted = Vec::new();
                scanner.scan(10, &seq[..split], |m| noted.push(m));
                scanner.scan(10 + split as u64, &seq[split..], |m| noted.push(m));
                assert_eq!(
                    noted,
                    [Modes {
                        from: 9 + seq.len() as u64,
                        set: expected,
                    }],
                    "seq={seq:?} split={split}"
                );
            }
        }
    }
}
