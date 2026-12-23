//! What a console program on Windows reads when text with characters outside ASCII is typed into
//! its terminal. A console program can read its input in four ways, and each is a test here. The
//! program is this test binary itself, started again on a pseudo console to run
//! `reads_the_console`, which writes what it read to a file.
//!
//! No step of the merge gate runs these tests: they exist only on Windows, and only
//! `scripts/check_engine_windows.ps1`, on a Windows machine, does.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{fs, path::Path, ptr, thread, time::Instant};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::ReadFile,
    System::Console::{
        ENABLE_VIRTUAL_TERMINAL_INPUT, GetConsoleCP, GetStdHandle, INPUT_RECORD, KEY_EVENT,
        ReadConsoleInputW, ReadConsoleW, STD_INPUT_HANDLE, SetConsoleCP, SetConsoleMode,
    },
    UI::Input::KeyboardAndMouse::VK_MENU,
};

mod support;
use support::*;

/// Files of the reading program's own folder: how it is to read (the supervisor passes only the
/// environment it knows, so the way cannot be a variable), and what it got.
const READING: &str = "soyeht-console-input-way.txt";
const RESULT: &str = "soyeht-console-input-read.txt";
/// The last character of every text, which ends the read.
const END: char = '~';
const UTF8: u32 = 65001;
const EMOJI: char = '😀';
/// Two bytes, three bytes, a combining mark and a character outside the BMP (a surrogate pair).
const TEXT: &str = "a→·çãé e\u{301} 😀 z~";
const PASTE: &str = "\x1b[200~→ novo · ação 😀\x1b[201~~";

fn typed(records: &[INPUT_RECORD]) -> Vec<u16> {
    let mut units = Vec::new();
    for record in records {
        if u32::from(record.EventType) != KEY_EVENT {
            continue;
        }
        // SAFETY: the event type says which member of the union holds the record.
        let key = unsafe { record.Event.KeyEvent };
        // SAFETY: both members of the character union are plain numbers.
        let unit = unsafe { key.uChar.UnicodeChar };
        eprintln!(
            "key down={} vk={:#x} scan={:#x} unit={unit:#06x} state={:#x}",
            key.bKeyDown, key.wVirtualKeyCode, key.wVirtualScanCode, key.dwControlKeyState
        );
        // The release of Alt carries the character of an Alt+number sequence.
        let composed = key.bKeyDown == 0 && key.wVirtualKeyCode == VK_MENU;
        if unit != 0 && (key.bKeyDown != 0 || composed) {
            units.extend(std::iter::repeat_n(unit, key.wRepeatCount.max(1).into()));
        }
    }
    units
}

fn read_records(input: HANDLE) -> String {
    let mut units: Vec<u16> = Vec::new();
    while !units.contains(&(END as u16)) {
        // SAFETY: the record is plain data and zero is a valid value for every field.
        let mut records: [INPUT_RECORD; 64] = unsafe { std::mem::zeroed() };
        let mut count = 0;
        // SAFETY: the buffer and the count live for the call.
        let read = unsafe {
            ReadConsoleInputW(
                input,
                records.as_mut_ptr(),
                records.len() as u32,
                &mut count,
            )
        };
        assert_ne!(read, 0, "{}", std::io::Error::last_os_error());
        units.extend(typed(&records[..count as usize]));
    }
    String::from_utf16_lossy(&units)
}

/// Reads until the bytes end as `TEXT` and `PASTE` do.
fn read_bytes(input: HANDLE) -> Vec<u8> {
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"z~") && !bytes.ends_with(b"~~") {
        let (mut chunk, mut count) = ([0u8; 0x100], 0);
        // SAFETY: the buffer and the count live for the call.
        let read = unsafe {
            ReadFile(
                input,
                chunk.as_mut_ptr(),
                chunk.len() as u32,
                &mut count,
                ptr::null_mut(),
            )
        };
        assert_ne!(read, 0, "{}", std::io::Error::last_os_error());
        bytes.extend(&chunk[..count as usize]);
    }
    bytes
}

fn read_wide(input: HANDLE) -> String {
    let mut units: Vec<u16> = Vec::new();
    let (z, end) = (u16::from(b'z'), END as u16);
    while !units.ends_with(&[z, end]) && !units.ends_with(&[end, end]) {
        let (mut chunk, mut count) = ([0u16; 0x100], 0);
        // SAFETY: the buffer and the count live for the call.
        let read = unsafe {
            ReadConsoleW(
                input,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut count,
                ptr::null(),
            )
        };
        assert_ne!(read, 0, "{}", std::io::Error::last_os_error());
        units.extend(&chunk[..count as usize]);
    }
    String::from_utf16_lossy(&units)
}

/// The reading program. In an ordinary run of the tests it has nothing to read and does nothing.
#[test]
fn reads_the_console() {
    let Ok(reading) = fs::read_to_string(READING) else {
        return;
    };
    // SAFETY: asks for a handle of this process.
    let input = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    let mode = if reading == "records" {
        0
    } else {
        ENABLE_VIRTUAL_TERMINAL_INPUT
    };
    // SAFETY: plain numbers in and out.
    eprintln!("input code page {}", unsafe { GetConsoleCP() });
    // SAFETY: the handle is the console's.
    assert_ne!(unsafe { SetConsoleMode(input, mode) }, 0);
    if reading == BYTES {
        // SAFETY: a plain number.
        assert_ne!(unsafe { SetConsoleCP(UTF8) }, 0);
    }
    println!("READY");
    let read = match reading.as_str() {
        "records" | "terminal-records" => read_records(input).into_bytes(),
        BYTES => read_bytes(input),
        "wide" => read_wide(input).into_bytes(),
        other => panic!("unknown reading {other}"),
    };
    let result = Path::new(RESULT);
    fs::write(result.with_extension("part"), read).unwrap();
    fs::rename(result.with_extension("part"), result).unwrap();
}

/// What a program that reads in the way `reading` gets when the supervisor is sent `writes`, one
/// input each.
fn reads(reading: &str, writes: &[&[u8]]) -> Vec<u8> {
    let (daemon, mut client) = Daemon::start();
    fs::write(daemon.directory.join(READING), reading).unwrap();
    let result = daemon.directory.join(RESULT);
    let mut config = daemon.shell();
    config.argv = vec![
        std::env::current_exe().unwrap().to_string_lossy().into(),
        "--exact".into(),
        "reads_the_console".into(),
        "--nocapture".into(),
    ];
    let instance = spawn(&mut client, config);
    let mut offset = 0;
    let shown = wait_text(&mut client, &instance.instance_id, &mut offset, "READY");
    eprintln!("{reading}: the terminal showed {shown:?}");
    for bytes in writes {
        input_bytes(&mut client, &instance.instance_id, bytes);
    }
    let deadline = Instant::now() + ASYNC_ASSERTION_TIMEOUT;
    while !result.exists() {
        assert!(Instant::now() < deadline, "{reading}: nothing was read");
        thread::sleep(std::time::Duration::from_millis(10));
    }
    let read = fs::read(&result).unwrap();
    close(&mut client, &instance);
    eprintln!("{reading}: read {:?}", String::from_utf8_lossy(&read));
    read
}

/// The ways that get every character.
const WHOLE: [&str; 3] = ["records", "terminal-records", "wide"];
/// The way that may lose the character outside the BMP: the console itself converts one UTF-16 unit
/// at a time there, so each half of the surrogate pair becomes U+FFFD.
const BYTES: &str = "utf8-bytes";

/// Sends `writes`, one input each, to a program that reads in the way `reading`, and checks that it
/// gets the text they make. For a program that reads bytes, two replacement characters in place of
/// the emoji are right too, and nothing else is: the rest of the text must be untouched.
fn assert_reads(reading: &str, writes: &[&[u8]]) {
    let text = String::from_utf8(writes.concat()).unwrap();
    let read = reads(reading, writes);
    let replaced = text.replace(EMOJI, "\u{FFFD}\u{FFFD}");
    assert!(
        read == text.as_bytes() || (reading == BYTES && read == replaced.as_bytes()),
        "{reading}: read {:?} ({read:02x?}), sent {text:?}",
        String::from_utf8_lossy(&read)
    );
}

#[test]
fn every_way_of_reading_the_console_gets_the_typed_text() {
    for reading in WHOLE.into_iter().chain([BYTES]) {
        assert_reads(reading, &[TEXT.as_bytes()]);
    }
}

#[test]
fn a_framed_paste_keeps_its_markers_and_its_text() {
    for reading in ["wide", BYTES] {
        assert_reads(reading, &[PASTE.as_bytes()]);
    }
}

#[test]
fn a_character_split_between_two_inputs_arrives_whole() {
    let bytes = TEXT.as_bytes();
    // Inside `→`, whose three bytes start at 1, and inside the four bytes of the emoji.
    let emoji = TEXT.find(EMOJI).unwrap();
    let writes = [&bytes[..2], &bytes[2..emoji + 1], &bytes[emoji + 1..]];
    for reading in WHOLE.into_iter().chain([BYTES]) {
        assert_reads(reading, &writes);
    }
}
