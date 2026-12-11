#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
//! `soyeht-avatar-build`: the program that finds a face and builds an avatar package from it
//! (ADR 0166, slice 9b). It sits beside `soyeht`, which runs it for `avatar build`, `avatar models`
//! and the face of `avatar check`, and beside the engine, which runs it for a build.
//!
//! It is a program of its own because it is the only one that loads the ONNX Runtime, a library
//! the person installs: on a Mac the hardened runtime refuses a library signed by another
//! developer unless the program that loads it says it may take one (ADR 0120), and no other
//! program should hold that exception.
//!
//! `[--data-dir DIR] models status | models install [--progress-file FILE] | build --source PNG --frames DIR --out DIR
//! [--progress true] | face --image PNG`; it answers with JSON, or fails with one line of JSON on
//! standard error that carries the stable `kind` of a failed build.

mod program;

use serde_json::Value;
use soyeht_cli::{Error, Result, flags::invalid};
use soyeht_protocol::{data_directory::resolve, profile::SELECTION_ENV};
use std::path::PathBuf;

const USAGE: &str = "[--data-dir DIR] models status | models install [--progress-file FILE] | \
build --source PNG --frames DIR --out DIR [--progress true] | face --image PNG";

fn run() -> Result<Value> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut directory = None;
    if args
        .first()
        .is_some_and(|argument| argument == "--data-dir")
    {
        // The flag needs its value: `--data-dir` last is an error, not a panic.
        if args.len() < 2 {
            return Err(Error::MissingDataDirectory);
        }
        let taken: Vec<String> = args.drain(..2).collect();
        directory = taken.get(1).map(PathBuf::from);
    }
    let (_, directory) = resolve(
        std::env::var_os(SELECTION_ENV).as_deref(),
        directory,
        soyeht_platform::dirs::data_base(),
    )?;
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["models", rest @ ..] => program::models_command(&directory, rest),
        ["build", rest @ ..] => program::build_command(&directory, rest),
        ["face", rest @ ..] => program::face_command(&directory, rest),
        _ => Err(invalid(USAGE)),
    }
}

fn main() {
    match run() {
        Ok(output) => match serde_json::to_string_pretty(&output) {
            Ok(text) => println!("{text}"),
            Err(error) => {
                eprintln!("{}", Error::from(error).report());
                std::process::exit(1);
            }
        },
        Err(error) => {
            eprintln!("{}", error.report());
            std::process::exit(1);
        }
    }
}
