use super::{Resizer, Session};
use crate::{
    child::{Child, Reach},
    io::Output,
};
use soyeht_platform::process::inspect::{Program, foreground_is_led_by, foreground_of_terminal};
use std::{
    fs::File,
    io,
    os::fd::{AsRawFd, FromRawFd},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    sync::Arc,
};

/// The master side of the terminal.
pub(super) struct Terminal(File);

impl Terminal {
    pub(super) fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let size = libc::winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: the borrowed FD and immutable winsize remain valid during ioctl.
        if unsafe { libc::ioctl(self.0.as_raw_fd(), libc::TIOCSWINSZ, &size) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(test)]
impl Resizer {
    /// The resizer of `terminal`, which may be a file that is no terminal at all.
    pub(crate) fn over(terminal: File) -> Self {
        Self(Arc::new(Terminal(terminal)))
    }
}

/// The program that leads the foreground process group of `terminal`.
pub(super) fn foreground(terminal: &Terminal, _child: &Child) -> io::Result<Vec<Program>> {
    foreground_of_terminal(&terminal.0)
}

/// Whether `pid` leads the foreground process group of `terminal` and can read it.
pub(super) fn has_terminal(terminal: &Terminal, _child: &Child, pid: u32) -> io::Result<bool> {
    foreground_is_led_by(&terminal.0, pid)
}

/// Opens a pseudo terminal of `rows` x `cols`; returns `(master, slave)`, both close-on-exec.
fn open(rows: u16, cols: u16) -> io::Result<(File, File)> {
    let mut master = -1;
    let mut slave = -1;
    let mut size = libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: openpty receives live output pointers and a valid winsize. A null
    // name and termios request the system defaults. Returned FDs are owned here.
    if unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut size,
        )
    } == -1
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openpty succeeded and returned two distinct, owned descriptors.
    let master = unsafe { File::from_raw_fd(master) };
    // SAFETY: the slave descriptor has not been wrapped or closed elsewhere.
    let slave = unsafe { File::from_raw_fd(slave) };
    for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
        // SAFETY: both file descriptors are valid and F_SETFD takes integer flags.
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok((master, slave))
}

/// The signals a terminal's keys and a shell's job control rely on. A supervisor started from a
/// background job of a non-interactive shell inherits some of them as ignored, and an ignored
/// signal stays ignored through `exec`, as does a blocked one: Ctrl+C would then end nothing.
const TERMINAL_SIGNALS: [libc::c_int; 7] = [
    libc::SIGHUP,
    libc::SIGINT,
    libc::SIGQUIT,
    libc::SIGTERM,
    libc::SIGTSTP,
    libc::SIGTTIN,
    libc::SIGTTOU,
];

/// Makes the child lead a new session whose controlling terminal is its standard input, which
/// the caller has attached to the slave side, and start with the default action for the signals
/// of the terminal and none of them blocked.
fn control_from_stdin(command: &mut Command) {
    // The person's shell gets the limit of open files the supervisor started with, not the raised one.
    soyeht_platform::descriptors::restore_in_child(command);
    // SAFETY: the closure uses only async-signal-safe syscalls between fork and
    // exec. Stdio has been attached by Command before this closure executes.
    unsafe {
        command.pre_exec(|| {
            for signal in TERMINAL_SIGNALS {
                if libc::signal(signal, libc::SIG_DFL) == libc::SIG_ERR {
                    return Err(io::Error::last_os_error());
                }
            }
            let mut none: libc::sigset_t = std::mem::zeroed();
            if libc::sigemptyset(&mut none) == -1
                || libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut()) == -1
            {
                return Err(io::Error::last_os_error());
            }
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            if libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

pub(super) fn spawn(mut command: Command, rows: u16, cols: u16) -> io::Result<Session> {
    let (master, slave) = open(rows, cols).map_err(crate::error::setup_failed)?;
    command.stdin(Stdio::from(slave.try_clone()?));
    command.stdout(Stdio::from(slave.try_clone()?));
    command.stderr(Stdio::from(slave));
    control_from_stdin(&mut command);
    let child = Child::new(command.spawn()?);
    let setup = crate::io::input_without_waiting(&master).and_then(|()| {
        Ok((
            Output::new(master.try_clone()?)?,
            Terminal(master.try_clone()?),
        ))
    });
    match setup {
        Ok((output, terminal)) => Ok(Session {
            child,
            input: master,
            output,
            resizer: Resizer(Arc::new(terminal)),
        }),
        Err(error) => {
            child.discard(Reach::Group);
            Err(error)
        }
    }
}
