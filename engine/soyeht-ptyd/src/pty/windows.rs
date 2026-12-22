use super::{Resizer, Session};
use crate::{
    child::Child,
    io::{Output, input_pipe, input_without_waiting},
};
use soyeht_platform::process::{
    inspect::Program,
    windows::{self as winproc, Console, Job, Launch},
};
use std::{fs::File, io, process::Command, sync::Arc};

/// The pseudo console of the session.
pub(super) type Terminal = Console;

/// The processes of the child's job: a pseudo console has no foreground group to ask.
pub(super) fn foreground(_terminal: &Terminal, child: &Child) -> io::Result<Vec<Program>> {
    child.programs()
}

/// Whether `pid` runs in the child's job. Whether it is the one that reads the console is not known.
pub(super) fn has_terminal(_terminal: &Terminal, child: &Child, pid: u32) -> io::Result<bool> {
    child.holds_running(pid)
}

pub(super) fn spawn(command: Command, rows: u16, cols: u16) -> io::Result<Session> {
    let (input_read, input_write) = input_pipe()?;
    let (output_read, output_write) = winproc::pipe()?;
    let console = Arc::new(
        Console::new(rows, cols, &input_read, &output_write).map_err(crate::error::setup_failed)?,
    );
    // The console now holds its own ends of both pipes.
    drop((input_read, output_write));
    let job = Job::new().map_err(crate::error::setup_failed)?;
    let (process, pid) = winproc::create_process(&Launch {
        command: &command,
        job: &job,
        console: Some(&console),
        stdio: None,
        inherit_environment: false,
    })?;
    let input = File::from(input_write);
    input_without_waiting(&input)?;
    Ok(Session {
        child: Child::new(process, pid, job, Some(Arc::clone(&console))),
        input,
        output: Output::new(File::from(output_read))?,
        resizer: Resizer(console),
    })
}
