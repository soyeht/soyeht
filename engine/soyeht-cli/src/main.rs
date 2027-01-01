#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod args;
mod avatar_commands;
mod avatar_program;
mod commands;
mod connect_commands;
mod crash_commands;
mod device_commands;
mod diagnostics_commands;
mod editor_commands;
mod service_commands;
mod session_hook;
mod task_commands;
mod uninstall_commands;

use commands::USAGE;
use serde_json::{Value, json};
use soyeht_cli::{Client, Error, Result};
use soyeht_protocol::{
    data_directory::resolve, handshake::PANE_BINDING_ENV, profile::SELECTION_ENV,
};
use std::{
    io::{self, Write},
    path::PathBuf,
    time::Duration,
};

/// What a command prints: the JSON every command answers with, or a text meant to be read or
/// pasted as it is.
enum Output {
    Json(Value),
    Text(String),
    /// The JSON of a command that could not do all of it: printed, with a failing exit status.
    Incomplete(Value),
    /// Nothing more to print: the command wrote what it had to, and this is its exit status.
    Exit(i32),
}

/// The product version of this program, from the one place that holds it (`CARGO_PKG_VERSION`).
fn version() -> Output {
    Output::Json(json!({"version":env!("CARGO_PKG_VERSION")}))
}

/// `report`, which failed when it has the field that says what the command could not do.
fn reported(report: Value, failed: &str) -> Output {
    if report.get(failed).is_some() {
        Output::Incomplete(report)
    } else {
        Output::Json(report)
    }
}

/// The answer of a command of the engine. Only `device revoke` may have done a part of its work: the
/// same field in the answer of another command is that answer's own.
fn answered(args: &[String], report: Value) -> Output {
    if args.iter().take(2).eq(["device", "revoke"]) {
        reported(report, device_commands::INCOMPLETE)
    } else {
        Output::Json(report)
    }
}

/// Runs the command line. `hook` says whether it is the session hook, which ends quietly
/// whatever stopped it (see `session_hook::ended_quietly`); it is known once the command is.
fn run(hook: &mut bool) -> Result<Output> {
    let mut requested = std::env::var_os(SELECTION_ENV);
    let mut directory = None;
    let mut args = std::env::args().skip(1).peekable();
    let mut bound = false;
    while args
        .peek()
        .is_some_and(|s| s.starts_with("--") || s == "-h")
    {
        let argument = args.next().ok_or(Error::MissingArgument)?;
        match argument.as_str() {
            "--profile" => requested = Some(args.next().ok_or(Error::MissingArgument)?.into()),
            "--data-dir" => {
                directory = Some(PathBuf::from(
                    args.next().ok_or(Error::MissingDataDirectory)?,
                ))
            }
            "--help" | "-h" => return Ok(Output::Json(json!({"usage":USAGE}))),
            "--version" => return Ok(version()),
            "--bound" => bound = true,
            _ => return Err(Error::InvalidArguments(USAGE.into())),
        }
    }
    let args: Vec<_> = args.collect();
    *hook = args
        .first()
        .is_some_and(|arg| matches!(arg.as_str(), "__session-hook" | "__experiment-hook"));
    // Help, version and an empty line need no profile and no engine.
    match args.first().map(String::as_str) {
        None => return Err(Error::InvalidArguments(USAGE.into())),
        Some("help") => {
            return match args.len() {
                1 => Ok(Output::Json(json!({"usage":USAGE}))),
                _ => Err(Error::InvalidArguments(USAGE.into())),
            };
        }
        Some("version") => {
            return match args.len() {
                1 => Ok(version()),
                _ => Err(Error::InvalidArguments(USAGE.into())),
            };
        }
        _ => {}
    }
    let (profile, directory) = resolve(
        requested.as_deref(),
        directory,
        soyeht_platform::dirs::data_base(),
    )?;
    if *hook {
        session_hook::keep_log(&directory);
        session_hook::end_by_the_deadline();
    }
    // These commands talk to the system's service manager and the files of the profile, not to
    // the engine, which may not be running (yet, or any more). `avatar` reads its catalogue and
    // the pictures it is given.
    match args.first().map(String::as_str) {
        Some("service") => {
            return service_commands::execute(profile, directory, &args[1..]).map(Output::Json);
        }
        Some("connect") => {
            return connect_commands::execute(profile, directory, &args[1..]).map(Output::Exit);
        }
        Some("uninstall") => {
            return uninstall_commands::execute(profile, directory, &args[1..])
                .map(|report| reported(report, uninstall_commands::LEFT_BEHIND));
        }
        Some("avatar") => {
            return avatar_commands::execute(directory, &args[1..]).map(Output::Json);
        }
        Some("crash-reports") => {
            return crash_commands::execute(directory, &args[1..]).map(Output::Json);
        }
        Some("diagnostics") => {
            return diagnostics_commands::execute(profile, directory, &args[1..]).map(Output::Text);
        }
        _ => {}
    }
    if !args.first().is_some_and(|arg| commands::is_command(arg)) {
        return Err(Error::InvalidArguments(USAGE.into()));
    }
    let hook = args.first().is_some_and(|arg| arg == "__experiment-hook");
    let connected = if hook {
        if bound {
            return Err(Error::InvalidArguments(
                "Experiment hook cannot use an agent binding".into(),
            ));
        }
        Client::connect_hook(&directory)
    } else if bound {
        let binding = std::env::var("SOYEHT_MCP_BINDING").map_err(|_| Error::MissingBinding)?;
        Client::connect_bound(&directory, &binding)
    } else if args
        .first()
        .is_some_and(|arg| arg == "message" || arg == "__session-hook")
    {
        let status_cmd = args.len() >= 2 && args[0] == "message" && args[1] == "status";
        match std::env::var(PANE_BINDING_ENV) {
            Ok(binding) if !binding.is_empty() => {
                let connected = if args.first().is_some_and(|arg| arg == "__session-hook") {
                    Client::connect_session_hook(&directory, &binding)
                } else {
                    Client::connect_bound(&directory, &binding)
                };
                connected.map_err(Error::for_pane_binding)
            }
            _ if status_cmd => Client::connect(&directory),
            _ => return Err(Error::MissingPaneBinding),
        }
    } else {
        Client::connect(&directory)
    };
    // An engine that answered is reachable, whatever it answered.
    let mut client = connected.map_err(|error| match error {
        Error::Remote(_) | Error::PaneBindingNotCurrent => error,
        other => Error::EngineUnavailable(Box::new(other)),
    })?;
    let report = commands::execute(&mut client, &args)?;
    Ok(answered(&args, report))
}

/// Writes `line` and a newline to standard output without `println!`. A closed pipe returns
/// `Ok(false)`, and the command ends quietly with its own status; any other write error is returned.
pub(crate) fn write_line(line: &str) -> io::Result<bool> {
    write_line_to(io::stdout().lock(), line)
}

fn write_line_to(mut writer: impl Write, line: &str) -> io::Result<bool> {
    let result = writer
        .write_all(line.as_bytes())
        .and_then(|()| writer.write_all(b"\n"))
        .and_then(|()| writer.flush());
    match result {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(false),
        Err(error) => Err(error),
    }
}

fn fail(error: &Error) -> ! {
    eprintln!("{}", error.report());
    std::process::exit(1);
}

fn main() {
    let mut hook = false;
    let outcome = run(&mut hook).and_then(|output| match output {
        Output::Json(value) => serde_json::to_string_pretty(&value)
            .map(|text| (text, 0))
            .map_err(Error::from),
        Output::Text(text) => Ok((text.trim_end().to_owned(), 0)),
        Output::Incomplete(report) => serde_json::to_string_pretty(&report)
            .map(|text| (text, 1))
            .map_err(Error::from),
        Output::Exit(status) => std::process::exit(status),
    });
    // The deadline of the hook answered, and is ending the process.
    if hook && !session_hook::answers() {
        std::thread::park_timeout(Duration::from_secs(1));
        std::process::exit(0);
    }
    match outcome {
        Ok((output, status)) => match write_line(&output) {
            Ok(_) if status != 0 => std::process::exit(status),
            Ok(_) => {}
            Err(error) if hook => session_hook::ended_quietly(&Error::from(error)),
            Err(error) => fail(&error.into()),
        },
        Err(error) if hook => {
            session_hook::ended_quietly(&error);
            // ignored: a hook always exits 0 even if stdout is closed or unwritable
            let _ = write_line("{}");
        }
        Err(error) => fail(&error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingWriter(io::ErrorKind);

    impl Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(self.0))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn hook_and_cli_write_line_ignores_broken_pipe_and_reports_other_errors() {
        let mut out = Vec::new();
        assert!(write_line_to(&mut out, "ok").unwrap());
        assert_eq!(out, b"ok\n");
        assert!(!write_line_to(FailingWriter(io::ErrorKind::BrokenPipe), "ok").unwrap());
        let error =
            write_line_to(FailingWriter(io::ErrorKind::PermissionDenied), "ok").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn only_a_revocation_ends_as_incomplete() {
        let answer = |command: &str| {
            let args: Vec<String> = command.split(' ').map(str::to_owned).collect();
            answered(&args, json!({device_commands::INCOMPLETE:"a pane is open"}))
        };
        assert!(matches!(answer("device revoke d"), Output::Incomplete(_)));
        assert!(matches!(answer("device list"), Output::Json(_)));
        assert!(matches!(answer("file read f"), Output::Json(_)));
    }
}
