//! Mouse reporting for terminal programs (xterm X10, normal 1000, button-motion 1002 and
//! any-motion 1003; default, UTF-8 and SGR encodings), and alternate-screen wheel arrows.

use super::TerminalScreen;
use crate::keys::{self, Modifiers};

/// The mouse reporting mode a program asked the terminal for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    None,
    /// X10 (`?9h`): button presses only, without modifiers.
    Press,
    /// Normal (`?1000h`): presses and releases, with modifiers.
    PressRelease,
    /// Button-event (`?1002h`): presses, releases and drags while a button is held.
    ButtonMotion,
    /// Any-event (`?1003h`): like `ButtonMotion`, plus pointer motion with no button held.
    AnyMotion,
}

impl Mode {
    pub fn active(self) -> bool {
        self != Self::None
    }
}

/// How coordinates and button state are encoded on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// Legacy 3-byte CSI M; cells past 223 cannot be represented and send nothing.
    Default,
    /// UTF-8 (`?1005h`): CSI M with UTF-8 encoded coordinates.
    Utf8,
    /// SGR (`?1006h`): `CSI < cb ; col ; row M` (or `m` on release).
    Sgr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

impl Button {
    fn code(self) -> u8 {
        match self {
            Self::Left => 0,
            Self::Middle => 1,
            Self::Right => 2,
            Self::WheelUp => 64,
            Self::WheelDown => 65,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Press,
    Drag,
    Release,
}

/// Highest 1-based cell coordinate the default single-byte encoding can represent (`223 + 32 = 255`).
const MAX_DEFAULT_CELL: u32 = 223;
/// Highest 1-based cell coordinate the 2-byte UTF-8 encoding can represent (`2015 + 32 = 2047`).
const MAX_UTF8_CELL: u32 = 2015;
const MOTION_BIT: u8 = 32;
const RELEASE_CODE: u8 = 3;
/// At most this many alternate-screen arrow keys for one wheel event.
pub const MAX_WHEEL_ARROWS: usize = 30;
/// At most this many mouse wheel reports for one wheel event.
pub const MAX_WHEEL_REPORTS: usize = 10;

fn modifier_bits(modifiers: Modifiers) -> u8 {
    let mut bits = 0;
    if modifiers.shift {
        bits |= 4;
    }
    if modifiers.alt {
        bits |= 8;
    }
    if modifiers.control {
        bits |= 16;
    }
    bits
}

/// Turns a pointer event at 0-based `(row, column)` into the bytes a terminal program expects.
/// Returns `None` when the mode does not ask for this action or the encoding cannot hold the cell.
pub fn encode(
    mode: Mode,
    encoding: Encoding,
    action: Action,
    button: Button,
    modifiers: Modifiers,
    (row, column): (u16, u16),
) -> Option<Vec<u8>> {
    match (mode, action) {
        (Mode::None, _) => return None,
        (Mode::Press, Action::Drag | Action::Release) => return None,
        (Mode::Press, Action::Press) if matches!(button, Button::WheelUp | Button::WheelDown) => {
            return None;
        }
        (Mode::PressRelease, Action::Drag) => return None,
        _ => {}
    }
    let mods = if mode == Mode::Press {
        0
    } else {
        modifier_bits(modifiers)
    };
    let cb = match action {
        Action::Press => button.code() | mods,
        Action::Drag => button.code() | MOTION_BIT | mods,
        Action::Release => match encoding {
            Encoding::Sgr => button.code() | mods,
            Encoding::Default | Encoding::Utf8 => RELEASE_CODE | mods,
        },
    };
    encode_cb(encoding, cb, action == Action::Release, (row, column))
}

/// Encodes pointer motion with no button held at 0-based `(row, column)` for `?1003h` (`AnyMotion`).
pub fn encode_motion(
    mode: Mode,
    encoding: Encoding,
    modifiers: Modifiers,
    cell: (u16, u16),
) -> Option<Vec<u8>> {
    if mode != Mode::AnyMotion {
        return None;
    }
    let cb = RELEASE_CODE | MOTION_BIT | modifier_bits(modifiers);
    encode_cb(encoding, cb, false, cell)
}

fn encode_cb(
    encoding: Encoding,
    cb: u8,
    release: bool,
    (row, column): (u16, u16),
) -> Option<Vec<u8>> {
    let col = u32::from(column) + 1;
    let row = u32::from(row) + 1;
    match encoding {
        Encoding::Default => {
            if col > MAX_DEFAULT_CELL || row > MAX_DEFAULT_CELL {
                return None;
            }
            Some(vec![
                0x1b,
                b'[',
                b'M',
                cb + 32,
                (col + 32) as u8,
                (row + 32) as u8,
            ])
        }
        Encoding::Utf8 => {
            if col > MAX_UTF8_CELL || row > MAX_UTF8_CELL {
                return None;
            }
            let mut bytes = Vec::with_capacity(9);
            bytes.extend_from_slice(b"\x1b[M");
            for value in [u32::from(cb) + 32, col + 32, row + 32] {
                let character = char::from_u32(value)?;
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(character.encode_utf8(&mut buf).as_bytes());
            }
            Some(bytes)
        }
        Encoding::Sgr => {
            let suffix = if release { 'm' } else { 'M' };
            Some(format!("\x1b[<{cb};{col};{row}{suffix}").into_bytes())
        }
    }
}

/// Tracks a button held down for the terminal program so that dragging reports each cell once
/// and a release anywhere still names the button that was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveDrag {
    button: Button,
    last_cell: (u16, u16),
}

impl ActiveDrag {
    pub fn start(button: Button, cell: (u16, u16)) -> Self {
        Self {
            button,
            last_cell: cell,
        }
    }

    pub fn button(&self) -> Button {
        self.button
    }

    /// Reports motion to `cell` only when it moved to a different cell than last reported.
    pub fn drag(
        &mut self,
        mode: Mode,
        encoding: Encoding,
        modifiers: Modifiers,
        cell: (u16, u16),
    ) -> Option<Vec<u8>> {
        if cell == self.last_cell {
            return None;
        }
        self.last_cell = cell;
        encode(mode, encoding, Action::Drag, self.button, modifiers, cell)
    }

    /// Reports the release of the held button at `cell`.
    pub fn release(
        self,
        mode: Mode,
        encoding: Encoding,
        modifiers: Modifiers,
        cell: (u16, u16),
    ) -> Option<Vec<u8>> {
        encode(
            mode,
            encoding,
            Action::Release,
            self.button,
            modifiers,
            cell,
        )
    }
}

fn repeat_bytes(one: &[u8], count: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(one.len() * count);
    for _ in 0..count {
        bytes.extend_from_slice(one);
    }
    bytes
}

/// Repeats a wheel report `count` times (at most `MAX_WHEEL_REPORTS`) as one byte string.
pub fn encode_wheel(
    mode: Mode,
    encoding: Encoding,
    up: bool,
    count: usize,
    modifiers: Modifiers,
    cell: (u16, u16),
) -> Option<Vec<u8>> {
    let count = count.min(MAX_WHEEL_REPORTS);
    if count == 0 {
        return None;
    }
    let button = if up {
        Button::WheelUp
    } else {
        Button::WheelDown
    };
    let one = encode(mode, encoding, Action::Press, button, modifiers, cell)?;
    Some(repeat_bytes(&one, count))
}

/// Arrow keys for `lines` wheel lines on the alternate screen (at most `MAX_WHEEL_ARROWS`).
pub fn alternate_scroll(up: bool, lines: usize, application_cursor: bool) -> Vec<u8> {
    let count = lines.min(MAX_WHEEL_ARROWS);
    if count == 0 {
        return Vec::new();
    }
    let key = if up { "up" } else { "down" };
    let Some(one) = keys::encode(key, None, Modifiers::default(), application_cursor) else {
        return Vec::new();
    };
    repeat_bytes(&one, count)
}

/// What a scroll gesture or wheel turn over a terminal does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WheelOutcome {
    /// Nothing moved and nothing needs to be sent.
    None,
    /// The view moved into or out of history: draw the screen again.
    Redraw,
    /// The program takes the scroll (mouse wheel report or alternate-screen arrows): send these bytes.
    Send(Vec<u8>),
}

/// Decides what a vertical scroll of `lines` (positive toward older lines) does to `screen`:
/// mouse wheel reports when `live` and the program asked for mouse reporting (except X10),
/// alternate-screen arrows when `live` and on the alternate screen at the live bottom, or
/// scrolling the view through history.
pub fn wheel(
    screen: &mut TerminalScreen,
    lines: f32,
    live: bool,
    modifiers: Modifiers,
    cell: Option<(u16, u16)>,
) -> WheelOutcome {
    if live {
        let mode = screen.mouse_mode();
        if mode.active() && mode != Mode::Press {
            let steps = screen.take_scroll_steps(lines, 3);
            if steps != 0
                && let Some(cell) = cell
                && let Some(bytes) = encode_wheel(
                    mode,
                    screen.mouse_encoding(),
                    steps > 0,
                    steps.unsigned_abs() as usize,
                    modifiers,
                    cell,
                )
            {
                return WheelOutcome::Send(bytes);
            }
            return WheelOutcome::None;
        }
        if screen.alternate_screen() && !screen.scrolled_back() {
            let steps = screen.take_scroll_steps(lines, 1);
            if steps != 0 {
                let bytes = alternate_scroll(
                    steps > 0,
                    steps.unsigned_abs() as usize,
                    screen.application_cursor(),
                );
                if !bytes.is_empty() {
                    return WheelOutcome::Send(bytes);
                }
            }
            return WheelOutcome::None;
        }
    }
    if screen.scroll_by(lines) {
        WheelOutcome::Redraw
    } else {
        WheelOutcome::None
    }
}

fn protocol_mode(mode: vt100::MouseProtocolMode) -> Mode {
    match mode {
        vt100::MouseProtocolMode::None => Mode::None,
        vt100::MouseProtocolMode::Press => Mode::Press,
        vt100::MouseProtocolMode::PressRelease => Mode::PressRelease,
        vt100::MouseProtocolMode::ButtonMotion => Mode::ButtonMotion,
        vt100::MouseProtocolMode::AnyMotion => Mode::AnyMotion,
    }
}

impl TerminalScreen {
    /// The mouse mode the program asked for, even while the view shows history (for releases).
    pub fn raw_mouse_mode(&self) -> Mode {
        self.read(Mode::None, |parser| {
            protocol_mode(parser.screen().mouse_protocol_mode())
        })
    }

    /// The mouse mode the program asked for, or `Mode::None` while the view shows history.
    pub fn mouse_mode(&self) -> Mode {
        self.read(Mode::None, |parser| {
            let screen = parser.screen();
            if screen.scrollback() > 0 {
                return Mode::None;
            }
            protocol_mode(screen.mouse_protocol_mode())
        })
    }

    /// How the program asked for mouse coordinates to be encoded.
    pub fn mouse_encoding(&self) -> Encoding {
        self.read(Encoding::Default, |parser| {
            match parser.screen().mouse_protocol_encoding() {
                vt100::MouseProtocolEncoding::Default => Encoding::Default,
                vt100::MouseProtocolEncoding::Utf8 => Encoding::Utf8,
                vt100::MouseProtocolEncoding::Sgr => Encoding::Sgr,
            }
        })
    }

    /// Whether the program takes vertical wheel events (mouse reporting other than X10, or the
    /// alternate screen while at the live bottom).
    pub fn takes_wheel(&self) -> bool {
        let mode = self.mouse_mode();
        (mode.active() && mode != Mode::Press) || (self.alternate_screen() && !self.scrolled_back())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Action::{Drag, Press, Release},
        Button::{Left, Middle, Right, WheelDown, WheelUp},
        *,
    };
    use crate::testing::screen;

    const NONE: Modifiers = Modifiers {
        control: false,
        alt: false,
        shift: false,
    };
    const ALL_MODS: Modifiers = Modifiers {
        control: true,
        alt: true,
        shift: true,
    };

    const OFF: (Mode, Encoding) = (Mode::None, Encoding::Sgr);
    const X10: (Mode, Encoding) = (Mode::Press, Encoding::Default);
    const NORMAL: (Mode, Encoding) = (Mode::PressRelease, Encoding::Default);
    const UTF8: (Mode, Encoding) = (Mode::PressRelease, Encoding::Utf8);
    const SGR: (Mode, Encoding) = (Mode::PressRelease, Encoding::Sgr);
    const MOTION: (Mode, Encoding) = (Mode::ButtonMotion, Encoding::Sgr);
    const ANY: (Mode, Encoding) = (Mode::AnyMotion, Encoding::Sgr);

    #[test]
    fn encodes_modes_encodings_buttons_and_modifiers() {
        let shift = Modifiers {
            shift: true,
            ..NONE
        };
        let alt = Modifiers { alt: true, ..NONE };
        let ctrl = Modifiers {
            control: true,
            ..NONE
        };
        type Case<'a> = (
            (Mode, Encoding),
            Action,
            Button,
            Modifiers,
            (u16, u16),
            Option<&'a [u8]>,
        );
        let cases: &[Case] = &[
            (OFF, Press, Left, NONE, (0, 0), None),
            // X10: presses only, modifiers ignored, no wheel reports.
            (X10, Press, Left, ALL_MODS, (0, 0), Some(b"\x1b[M !!")),
            (X10, Release, Left, NONE, (0, 0), None),
            (X10, Drag, Left, NONE, (0, 1), None),
            (X10, Press, WheelUp, NONE, (0, 0), None),
            (X10, Press, WheelDown, NONE, (0, 0), None),
            // Normal (1000): presses and releases with modifiers, no drag.
            (
                NORMAL,
                Press,
                Middle,
                shift,
                (4, 9),
                Some(&[0x1b, b'[', b'M', 37, 42, 37]),
            ),
            (
                NORMAL,
                Release,
                Right,
                alt,
                (0, 0),
                Some(&[0x1b, b'[', b'M', 43, 33, 33]),
            ),
            (NORMAL, Drag, Left, NONE, (0, 1), None),
            // Default coordinate limit: 1-based 223 fits, 224 sends nothing.
            (
                NORMAL,
                Press,
                Left,
                NONE,
                (222, 222),
                Some(&[0x1b, b'[', b'M', 32, 255, 255]),
            ),
            (NORMAL, Press, Left, NONE, (0, 223), None),
            (NORMAL, Press, Left, NONE, (223, 0), None),
            // UTF-8 encoding handles cells past 223 (col 224 -> U+0100 = 0xc4 0x80).
            (
                UTF8,
                Press,
                Left,
                NONE,
                (0, 223),
                Some(&[0x1b, b'[', b'M', 32, 0xc4, 0x80, 33]),
            ),
            // SGR encoding: release uses 'm' with the button's own number.
            (SGR, Press, Right, ctrl, (9, 19), Some(b"\x1b[<18;20;10M")),
            (SGR, Release, Right, NONE, (9, 19), Some(b"\x1b[<2;20;10m")),
            (
                SGR,
                Release,
                Middle,
                NONE,
                (0, 300),
                Some(b"\x1b[<1;301;1m"),
            ),
            // Wheel buttons 64 and 65.
            (SGR, Press, WheelUp, NONE, (2, 3), Some(b"\x1b[<64;4;3M")),
            (
                SGR,
                Press,
                WheelDown,
                ALL_MODS,
                (2, 3),
                Some(b"\x1b[<93;4;3M"),
            ),
            // ButtonMotion (1002) and AnyMotion (1003): motion adds 32.
            (MOTION, Drag, Left, NONE, (1, 2), Some(b"\x1b[<32;3;2M")),
            (ANY, Drag, Right, alt, (1, 2), Some(b"\x1b[<42;3;2M")),
        ];
        for &((mode, encoding), action, button, modifiers, cell, expected) in cases {
            assert_eq!(
                encode(mode, encoding, action, button, modifiers, cell),
                expected.map(<[u8]>::to_vec),
                "{mode:?} {encoding:?} {action:?} {button:?} {modifiers:?} {cell:?}"
            );
        }
    }

    #[test]
    fn dragging_reports_each_cell_once_and_releases_with_the_pressed_button() {
        let mut drag = ActiveDrag::start(Button::Middle, (1, 1));
        assert_eq!(
            drag.drag(Mode::ButtonMotion, Encoding::Sgr, NONE, (1, 1)),
            None
        );
        assert_eq!(
            drag.drag(Mode::ButtonMotion, Encoding::Sgr, NONE, (1, 2)),
            Some(b"\x1b[<33;3;2M".to_vec())
        );
        assert_eq!(
            drag.drag(Mode::ButtonMotion, Encoding::Sgr, NONE, (1, 2)),
            None
        );
        assert_eq!(
            drag.release(Mode::ButtonMotion, Encoding::Sgr, NONE, (1, 2)),
            Some(b"\x1b[<1;3;2m".to_vec())
        );
    }

    #[test]
    fn alternate_screen_wheel_sends_arrows_capped_at_limit() {
        let cases: &[(bool, usize, bool, &[u8])] = &[
            (true, 0, false, b""),
            (true, 1, false, b"\x1b[A"),
            (true, 3, false, b"\x1b[A\x1b[A\x1b[A"),
            (false, 3, false, b"\x1b[B\x1b[B\x1b[B"),
            (true, 3, true, b"\x1bOA\x1bOA\x1bOA"),
            (false, 3, true, b"\x1bOB\x1bOB\x1bOB"),
        ];
        for &(up, lines, app_cursor, expected) in cases {
            assert_eq!(alternate_scroll(up, lines, app_cursor), expected);
        }
        assert_eq!(
            alternate_scroll(true, 50, false).len(),
            3 * MAX_WHEEL_ARROWS
        );
    }

    #[test]
    fn wheel_reports_repeat_up_to_limit_and_skip_x10() {
        assert_eq!(
            encode_wheel(Mode::Press, Encoding::Default, true, 1, NONE, (0, 0)),
            None
        );
        assert_eq!(
            encode_wheel(Mode::PressRelease, Encoding::Sgr, true, 0, NONE, (0, 0)),
            None
        );
        assert_eq!(
            encode_wheel(Mode::PressRelease, Encoding::Sgr, true, 2, NONE, (2, 3)),
            Some(b"\x1b[<64;4;3M\x1b[<64;4;3M".to_vec())
        );
        let capped =
            encode_wheel(Mode::PressRelease, Encoding::Sgr, false, 20, NONE, (2, 3)).unwrap();
        assert_eq!(capped, b"\x1b[<65;4;3M".repeat(MAX_WHEEL_REPORTS));
    }

    #[test]
    fn screen_reports_mouse_protocol_unless_scrolled_back() {
        let cases: &[(&str, Mode, Encoding)] = &[
            ("", Mode::None, Encoding::Default),
            ("\x1b[?9h", Mode::Press, Encoding::Default),
            ("\x1b[?1000h\x1b[?1006h", Mode::PressRelease, Encoding::Sgr),
            ("\x1b[?1002h\x1b[?1005h", Mode::ButtonMotion, Encoding::Utf8),
            ("\x1b[?1003h", Mode::AnyMotion, Encoding::Default),
        ];
        for &(seq, mode, encoding) in cases {
            let term = screen(4, 10, seq);
            assert_eq!(term.mouse_mode(), mode, "{seq:?}");
            assert_eq!(term.mouse_encoding(), encoding, "{seq:?}");
        }
        let history: String = (0..20).map(|n| format!("line {n}\r\n")).collect();
        let mut term = screen(4, 10, &format!("{history}\x1b[?1000h\x1b[?1006h"));
        assert_eq!(term.mouse_mode(), Mode::PressRelease);
        assert!(term.takes_wheel());
        term.scroll(2);
        assert_eq!(term.mouse_mode(), Mode::None);
        assert_eq!(term.raw_mouse_mode(), Mode::PressRelease);
        assert!(!term.takes_wheel());
        assert!(!screen(4, 10, "").takes_wheel());
        assert!(!screen(4, 10, "\x1b[?9h").takes_wheel());
        assert!(screen(4, 10, "\x1b[?1049h").takes_wheel());
    }

    #[test]
    fn wheel_routes_to_mouse_reports_alternate_arrows_or_history() {
        let mut mouse_term = screen(4, 10, "\x1b[?1000h\x1b[?1006hhello");
        assert_eq!(
            wheel(&mut mouse_term, 3.0, true, NONE, Some((1, 2))),
            WheelOutcome::Send(b"\x1b[<64;3;2M".to_vec())
        );
        assert!(!mouse_term.scrolled_back());

        let mut alt_term = screen(4, 10, "\x1b[?1049hhello");
        assert_eq!(
            wheel(&mut alt_term, 2.0, true, NONE, Some((0, 0))),
            WheelOutcome::Send(b"\x1b[A\x1b[A".to_vec())
        );
        assert!(!alt_term.scrolled_back());

        let history: String = (0..20).map(|n| format!("line {n}\r\n")).collect();
        let mut plain = screen(4, 10, &history);
        assert_eq!(
            wheel(&mut plain, 2.0, true, NONE, Some((0, 0))),
            WheelOutcome::Redraw
        );
        assert!(plain.scrolled_back());

        // Not live (e.g. Shift held or disconnected): falls through to history instead of sending.
        let mut alt_offline = screen(4, 10, &format!("{history}\x1b[?1000h\x1b[?1006h"));
        assert_eq!(
            wheel(&mut alt_offline, 2.0, false, NONE, Some((0, 0))),
            WheelOutcome::Redraw
        );
        assert!(alt_offline.scrolled_back());
    }

    #[test]
    fn any_motion_encodes_no_button_movement_only_in_1003() {
        for mode in [
            Mode::None,
            Mode::Press,
            Mode::PressRelease,
            Mode::ButtonMotion,
        ] {
            assert_eq!(encode_motion(mode, Encoding::Sgr, NONE, (1, 2)), None);
        }
        let alt = Modifiers { alt: true, ..NONE };
        assert_eq!(
            encode_motion(Mode::AnyMotion, Encoding::Sgr, NONE, (1, 2)),
            Some(b"\x1b[<35;3;2M".to_vec())
        );
        assert_eq!(
            encode_motion(Mode::AnyMotion, Encoding::Sgr, alt, (1, 2)),
            Some(b"\x1b[<43;3;2M".to_vec())
        );
        assert_eq!(
            encode_motion(Mode::AnyMotion, Encoding::Default, NONE, (0, 0)),
            Some(vec![0x1b, b'[', b'M', 67, 33, 33])
        );
    }
}
