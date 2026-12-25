#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

use soyeht_platform::log::stderr_rotation::{self, StderrRotation};
use soyeht_protocol::{
    data_directory::{data_directory, selected_profile},
    profile::{PTYD_LOG, SELECTION_ENV},
};
use soyeht_ptyd::{Error, Result};
use std::{
    env,
    path::PathBuf,
    process::ExitCode,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// The bound on `ptyd.log`, from the moment this supervisor is the only one of its folder.
type Log = Arc<Mutex<Option<StderrRotation>>>;

fn main() -> ExitCode {
    let log = Log::default();
    let status = match run(&log) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Copy diagnostics keeps only structured lines, so the reason it will not start is one:
            // its kind, never the text, which can carry a path (ADR 0088).
            soyeht_platform::log::failure("ptyd.startup_failed", &error);
            // The text a person reads in the terminal or the log: not the `Debug` form.
            eprintln!("soyeht-ptyd: {error}");
            ExitCode::FAILURE
        }
    };
    // After the reason above, which belongs in the live file and not in one put aside.
    end_log(&log);
    status
}

fn run(log: &Log) -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.as_slice() == ["--protocol-version"] {
        println!("{}", soyeht_ptyd::wire::VERSION);
        return Ok(());
    }
    #[cfg(unix)]
    if let [flag, fd] = args.as_slice()
        && flag == "--pipe-guard"
    {
        let fd = fd.parse().map_err(|_| Error::InvalidGuardianFd)?;
        soyeht_ptyd::pipe_guard::run(fd)?;
        return Ok(());
    }
    // One descriptor or more for every terminal and agent: the limit a service starts with holds
    // about seventy panes. The guardian above is not a supervisor and keeps the one it got.
    soyeht_platform::descriptors::raise_and_log();
    let directory = match args.as_slice() {
        [] => {
            let profile = selected_profile(env::var_os(SELECTION_ENV).as_deref())?;
            data_directory(profile, soyeht_platform::dirs::data_base())?
        }
        [flag, path] if flag == "--data-dir" => PathBuf::from(path),
        _ => return Err(Error::InvalidArguments),
    };
    // A panic on the main thread ends the supervisor and the service manager starts it again; the
    // report it leaves is what the next window tells the person about (ADR 0127).
    soyeht_platform::crash::install(soyeht_platform::crash::Settings {
        program: soyeht_platform::crash::Program::Supervisor,
        data: directory.clone(),
        log: PTYD_LOG,
    });
    let at_exit = Arc::clone(log);
    soyeht_ptyd::server::run(
        &directory,
        || *kept(log) = stderr_rotation::bound_stderr(),
        move || end_log(&at_exit),
    )
}

fn kept(log: &Log) -> MutexGuard<'_, Option<StderrRotation>> {
    log.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes the last lines into the file.
fn end_log(log: &Log) {
    drop(kept(log).take());
}
