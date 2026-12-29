//! The foreground program of a terminal on macOS and Linux.

use super::{Link, Program, bounded, bounded_executable};
#[cfg(any(target_os = "linux", target_os = "android"))]
use crate::program::at_its_path;
use std::{io, os::fd::AsRawFd};

/// The program that leads the foreground process group of the terminal whose master side is
/// `terminal`: empty when the group has no leader left to read (it ended while its children
/// went on) or the process cannot be read. A terminal with no foreground group is an error.
///
/// # Errors
/// The system's error when `terminal` is not a terminal master.
pub fn foreground_of_terminal(terminal: &impl AsRawFd) -> io::Result<Vec<Program>> {
    Ok(foreground_leader(terminal)?
        .and_then(program_of)
        .into_iter()
        .collect())
}

/// Whether the foreground process group of the terminal whose master side is `terminal` is the one
/// `pid` leads, and `pid` can read it. A leader that has ended or is suspended counts as gone
/// although the terminal still names its group: the shell that waits for it takes the terminal back
/// only after it has seen the change, and input written in between is the shell's.
///
/// # Errors
/// The system's error when `terminal` is not a terminal master or the process cannot be read.
pub fn foreground_is_led_by(terminal: &impl AsRawFd, pid: u32) -> io::Result<bool> {
    Ok(foreground_leader(terminal)? == Some(pid) && can_read(pid)?)
}

/// The process that leads the foreground process group of `terminal`, or `None` when the group has
/// no leader left.
fn foreground_leader(terminal: &impl AsRawFd) -> io::Result<Option<u32>> {
    // SAFETY: the descriptor is open for the call, which only reads the terminal's state.
    let group = unsafe { libc::tcgetpgrp(terminal.as_raw_fd()) };
    if group == -1 {
        return Err(io::Error::last_os_error());
    }
    // The group may have ended and the number been given to another process since it was read:
    // the pid is the leader only while it still leads that group.
    // SAFETY: `getpgid` only reads the process table.
    if unsafe { libc::getpgid(group) } != group {
        return Ok(None);
    }
    let Ok(leader) = u32::try_from(group) else {
        return Ok(None);
    };
    Ok(Some(leader))
}

/// Whether the process, which its group was just read of, can read the terminal: it has not ended
/// (one that has stays in the process table until its parent collects it) and is not suspended.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn can_read(pid: u32) -> io::Result<bool> {
    match crate::process::unix::stat_after_name(pid) {
        // `Z` waits to be collected, `X` is being removed and `T` is suspended. `t` is held by a
        // debugger, and a program that is suspended while it is debugged shows as `t` too, so it is
        // refused as well: a message to a debugged program waits.
        Ok(fields) => Ok(!fields.trim_start().starts_with(['Z', 'X', 'T', 't'])),
        // It was collected since its group was read: the entry is gone, or went while it was read.
        // With no `/proc` at all nothing can be told, which is the caller's error to hear of.
        Err(error)
            if error.raw_os_error() == Some(libc::ESRCH)
                || (error.kind() == io::ErrorKind::NotFound
                    && std::path::Path::new("/proc/self").exists()) =>
        {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

/// Whether the process, which its group was just read of, can read the terminal: it has not ended
/// (`proc_pidinfo` does not find one that has) and is not suspended.
#[cfg(target_os = "macos")]
fn can_read(pid: u32) -> io::Result<bool> {
    let pid = libc::pid_t::try_from(pid).map_err(io::Error::other)?;
    match crate::process::unix::bsd_info(pid) {
        // Only the states of a live process: any other, a new one of the system's included, is no.
        Ok(info) => Ok(matches!(info.pbi_status, libc::SRUN | libc::SSLEEP)),
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => Ok(false),
        Err(error) => Err(error),
    }
}

/// The file the process `pid` runs, or `None` when it has ended or cannot be read.
pub fn executable_of(pid: u32) -> Option<String> {
    read_process(pid)?.0
}

/// What the process `pid` runs.
///
/// # Errors
/// [`io::ErrorKind::NotFound`] when it has ended or cannot be read.
pub fn program(pid: u32) -> io::Result<Program> {
    program_of(pid).ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// Where the process `pid` stands.
///
/// # Errors
/// [`io::ErrorKind::NotFound`] when no such process exists, [`io::ErrorKind::PermissionDenied`]
/// when it is one of another user that the system keeps to itself (macOS), and the system's error
/// otherwise.
pub fn link(pid: u32) -> io::Result<Link> {
    read_link(pid).map_err(|error| match error.raw_os_error() {
        Some(libc::ESRCH) => io::ErrorKind::NotFound.into(),
        _ => error,
    })
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn read_link(pid: u32) -> io::Result<Link> {
    /// Where the parent and the start time stand among the fields after the name.
    const PARENT: usize = 1;
    const STARTED: usize = 19;
    let stat = crate::process::unix::stat_after_name(pid)?;
    let field = |at: usize| {
        let field = stat.split_whitespace().nth(at);
        field.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))
    };
    let parent: u32 = field(PARENT)?.parse().map_err(io::Error::other)?;
    Ok(Link {
        parent: Some(parent).filter(|parent| *parent != 0),
        started: field(STARTED)?.parse().map_err(io::Error::other)?,
    })
}

#[cfg(target_os = "macos")]
fn read_link(pid: u32) -> io::Result<Link> {
    let pid = libc::pid_t::try_from(pid).map_err(io::Error::other)?;
    let info = crate::process::unix::bsd_info(pid)?;
    Ok(Link {
        parent: Some(info.pbi_ppid).filter(|parent| *parent != 0),
        // Microseconds: the seconds and the rest of them come apart.
        started: info
            .pbi_start_tvsec
            .saturating_mul(1_000_000)
            .saturating_add(info.pbi_start_tvusec),
    })
}

/// What the process `pid` runs, or `None` when it has ended or cannot be read (another user's).
fn program_of(pid: u32) -> Option<Program> {
    let (executable, arguments) = read_process(pid)?;
    Some(Program {
        pid,
        parent: None,
        executable: bounded_executable(executable),
        arguments: bounded(arguments),
    })
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn read_process(pid: u32) -> Option<(Option<String>, Vec<String>)> {
    // ignored: the process may have ended since it was named; it then has no program to report
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let executable = std::fs::read_link(format!("/proc/{pid}/exe"))
        // ignored: a process of another user, or one that ended, has no readable file; its
        // arguments still name it
        .ok()
        // A replaced file reads as "<path> (deleted)"; the harness is still the one at the path.
        // ignored: a path that is not text is not a harness's
        .and_then(|path| at_its_path(&path).to_str().map(str::to_owned));
    Some((executable, split_nul(&cmdline)))
}

/// The NUL-separated words of a process's command line, as text.
#[cfg(any(target_os = "linux", target_os = "android", test))]
fn split_nul(bytes: &[u8]) -> Vec<String> {
    let bytes = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    if bytes.is_empty() {
        return Vec::new();
    }
    bytes
        .split(|byte| *byte == 0)
        .map(|word| String::from_utf8_lossy(word).into_owned())
        .collect()
}

#[cfg(target_os = "macos")]
fn read_process(pid: u32) -> Option<(Option<String>, Vec<String>)> {
    let pid = libc::pid_t::try_from(pid).ok()?;
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is as long as the size says, and the call fills at most that.
    let written = unsafe {
        libc::proc_pidpath(
            pid,
            path.as_mut_ptr().cast(),
            u32::try_from(path.len()).ok()?,
        )
    };
    let executable = usize::try_from(written)
        .ok()
        .filter(|written| *written > 0)
        .and_then(|written| String::from_utf8(path.get(..written)?.to_vec()).ok());
    let (_, arguments) = parse_process_arguments(&process_arguments(pid)?)?;
    Some((executable, arguments))
}

/// What `sysctl(KERN_PROCARGS2)` holds for `pid`: the argument count, the executable path, then
/// the arguments and the environment.
#[cfg(target_os = "macos")]
fn process_arguments(pid: libc::pid_t) -> Option<Vec<u8>> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    // SAFETY: a null buffer only asks how many bytes the answer takes; `name` has 3 entries.
    let asked = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if asked == -1 || size == 0 {
        return None;
    }
    // The process may have started more since the size was asked.
    let mut buffer = vec![0u8; size + size / 4];
    let mut size = buffer.len();
    // SAFETY: the buffer is `size` bytes, which the call updates to the bytes it filled.
    let read = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            3,
            buffer.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if read == -1 {
        return None;
    }
    buffer.truncate(size);
    Some(buffer)
}

/// The executable path and `argv` of a `KERN_PROCARGS2` answer: a native-endian `argc`, the path
/// and its NUL padding, then `argc` NUL-terminated arguments (the environment follows and is
/// never read).
#[cfg(any(target_os = "macos", test))]
fn parse_process_arguments(buffer: &[u8]) -> Option<(String, Vec<String>)> {
    let count = usize::try_from(i32::from_ne_bytes(buffer.get(..4)?.try_into().ok()?)).ok()?;
    let rest = buffer.get(4..)?;
    let path_end = rest.iter().position(|byte| *byte == 0)?;
    let path = String::from_utf8_lossy(&rest[..path_end]).into_owned();
    let mut rest = &rest[path_end..];
    let padding = rest.iter().take_while(|byte| **byte == 0).count();
    rest = &rest[padding..];
    let mut arguments = Vec::new();
    for _ in 0..count.min(super::MAX_ARGUMENTS) {
        let end = rest
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(rest.len());
        arguments.push(String::from_utf8_lossy(&rest[..end]).into_owned());
        rest = rest.get(end + 1..).unwrap_or(&[]);
    }
    Some((path, arguments))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{eventually, serialize_processes};
    use std::{
        fs::File,
        io::Write,
        os::{fd::FromRawFd, unix::process::CommandExt},
        process::{Child, Command, Stdio},
    };

    /// A new terminal: its master and its slave side.
    fn terminal() -> (File, File) {
        let mut master = -1;
        let mut slave = -1;
        // SAFETY: openpty gets live out pointers and no name, termios or size.
        let opened = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(opened, 0, "{}", io::Error::last_os_error());
        // SAFETY: openpty returned two descriptors that nothing else owns.
        unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) }
    }

    /// Reads what `terminal` shows, and drops it, until its programs are gone: a program that ends
    /// waits for its output to be read, on macOS.
    fn discard_output(terminal: &File) {
        let mut terminal = terminal.try_clone().unwrap();
        std::thread::spawn(move || io::copy(&mut terminal, &mut io::sink()));
    }

    /// A program that is ended and collected with the test, whether it passes or not.
    struct Ended(Child);

    impl Drop for Ended {
        fn drop(&mut self) {
            self.0.kill().unwrap();
            self.0.wait().unwrap();
        }
    }

    /// Starts `command` as the leader of a session whose terminal is `slave`.
    fn start_on(slave: File, mut command: Command) -> Child {
        command
            .stdin(Stdio::from(slave.try_clone().unwrap()))
            .stdout(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave));
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            command.pre_exec(|| {
                let session = libc::setsid();
                let terminal = libc::ioctl(0, libc::TIOCSCTTY as _, 0);
                if session == -1 || terminal == -1 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
        command.spawn().unwrap()
    }

    fn signal(pid: u32, signal: libc::c_int) {
        // SAFETY: the pid is a process this test started and that nobody has collected.
        let sent = unsafe { libc::kill(libc::pid_t::try_from(pid).unwrap(), signal) };
        assert_eq!(sent, 0);
    }

    /// The number of the group the terminal names, whether or not anything of it runs.
    fn foreground_group(terminal: &File) -> u32 {
        // SAFETY: the descriptor is open for the call, which only reads the terminal's state.
        let group = unsafe { libc::tcgetpgrp(terminal.as_raw_fd()) };
        u32::try_from(group).unwrap()
    }

    #[test]
    fn a_command_line_is_split_at_its_nul_bytes() {
        assert_eq!(split_nul(b"claude\0--flag\0"), ["claude", "--flag"]);
        assert_eq!(split_nul(b"a\0\0b\0"), ["a", "", "b"]);
        assert!(split_nul(b"").is_empty());
    }

    #[test]
    fn a_macos_argument_block_gives_the_path_and_the_arguments_only() {
        let mut block = 3i32.to_ne_bytes().to_vec();
        block.extend(b"/home/x/.local/share/cursor-agent/versions/2026.09.02/node\0\0\0");
        block.extend(b"/home/x/.local/bin/cursor-agent\0--use-system-ca\0index.js\0");
        block.extend(b"HOME=/home/x\0PATH=/bin\0");
        let (path, arguments) = parse_process_arguments(&block).unwrap();
        assert_eq!(
            path,
            "/home/x/.local/share/cursor-agent/versions/2026.09.02/node"
        );
        assert_eq!(
            arguments,
            [
                "/home/x/.local/bin/cursor-agent",
                "--use-system-ca",
                "index.js"
            ]
        );
        assert!(parse_process_arguments(b"\x01").is_none());
    }

    #[test]
    fn the_foreground_of_a_terminal_is_the_program_that_leads_its_group() {
        let _serial = serialize_processes();
        let (master, slave) = terminal();
        let mut command = Command::new("sleep");
        command.arg("30");
        let mut child = start_on(slave, command);
        let found = foreground_of_terminal(&master).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pid, child.id());
        assert_eq!(found[0].arguments, ["sleep", "30"]);
        // A multicall binary (coreutils on a system that keeps one) runs under another file name.
        assert!(
            found[0]
                .executable
                .as_deref()
                .is_some_and(|path| !path.is_empty())
        );
    }

    #[test]
    fn the_terminal_is_a_programs_own_only_from_its_start_to_its_end() {
        let _serial = serialize_processes();
        let (mut master, slave) = terminal();
        // An interactive shell, as a pane's, gives each command a group of its own.
        let mut command = Command::new("/bin/sh");
        command.arg("-i").env_remove("ENV");
        discard_output(&master);
        let shell = Ended(start_on(slave, command));
        eventually("the shell never had the terminal", || {
            foreground_is_led_by(&master, shell.0.id()).unwrap()
        });
        // No group is numbered 0, which `tcgetpgrp` gives for a terminal with no foreground group.
        assert!(!foreground_is_led_by(&master, 0).unwrap());

        master.write_all(b"sleep 30\n").unwrap();
        let mut program = 0;
        eventually("the shell never started its program", || {
            program = foreground_leader(&master).unwrap().unwrap_or(0);
            program != 0 && program != shell.0.id()
        });
        assert!(foreground_is_led_by(&master, program).unwrap());
        assert!(!foreground_is_led_by(&master, shell.0.id()).unwrap());

        // The program is suspended, and later ends, while the shell cannot look: the terminal
        // still names its group, and what is written now would be the shell's.
        let still_named = || foreground_group(&master) == program;
        signal(shell.0.id(), libc::SIGSTOP);
        signal(program, libc::SIGSTOP);
        eventually("a suspended program still counts as reading", || {
            !foreground_is_led_by(&master, program).unwrap()
        });
        assert!(still_named());
        signal(program, libc::SIGCONT);
        eventually("a program that goes on has no terminal", || {
            foreground_is_led_by(&master, program).unwrap()
        });
        signal(program, libc::SIGKILL);
        eventually("a program that ended still counts as reading", || {
            !foreground_is_led_by(&master, program).unwrap()
        });
        assert!(still_named());

        signal(shell.0.id(), libc::SIGCONT);
        eventually("the shell never took the terminal back", || {
            foreground_is_led_by(&master, shell.0.id()).unwrap()
        });
        assert!(!foreground_is_led_by(&master, program).unwrap());
    }

    #[test]
    fn a_process_says_its_parent_its_start_and_what_it_runs_until_it_ends() {
        let _serial = serialize_processes();
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = child.id();
        let first = link(pid).unwrap();
        assert_eq!(first.parent, Some(std::process::id()));
        assert_eq!(link(pid).unwrap(), first);
        // Until it runs the new program, a child is still a copy of this one.
        eventually("the child never ran its program", || {
            program(pid).is_ok_and(|program| program.arguments == ["sleep", "30"])
        });
        assert_eq!(link(pid).unwrap(), first, "a program run keeps the start");
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(link(pid).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(program(pid).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_file_that_is_not_a_terminal_has_no_foreground() {
        let file = File::open("/dev/null").unwrap();
        assert!(foreground_of_terminal(&file).is_err());
        assert!(foreground_is_led_by(&file, std::process::id()).is_err());
    }
}
