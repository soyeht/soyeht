use std::collections::{BTreeMap, BTreeSet};

/// What to send to a process group.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GroupSignal {
    /// Ends every process of the group at once.
    Kill,
    /// Asks the group to stop, as closing its terminal does.
    Terminate,
}

/// Signals the process group that `leader` leads. A process that left the group with its own
/// session stays. Nothing happens for a pid that cannot name a group of ours (0 and 1 would
/// reach every process or the init process).
///
/// `leader` must be a child of this process that was started as a group leader, never a pid
/// loaded from a previous run's record. It may already have been reaped: the number stays
/// reserved as a group id while any member lives, so the signal still reaches the members that
/// outlived their leader. Once no member is left the number is free for reuse, so callers
/// signal right after they learn the leader ended, not later.
pub fn signal_group(leader: u32, signal: GroupSignal) {
    let signal = match signal {
        GroupSignal::Kill => libc::SIGKILL,
        GroupSignal::Terminate => libc::SIGTERM,
    };
    if let Ok(leader) = libc::pid_t::try_from(leader)
        && leader > 1
    {
        // SAFETY: signalling only sends a signal. The caller's child is not reaped, so its pid
        // still names the group it leads.
        unsafe {
            libc::kill(-leader, signal);
        }
    }
}

/// Sends the stop request to the process `pid`, which [`super::terminate`] has checked is neither
/// 0, 1 nor this process.
pub(super) fn terminate(pid: u32) -> std::io::Result<()> {
    let pid = libc::pid_t::try_from(pid)
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    // SAFETY: signalling only sends a signal; the caller got the pid from the lock the process
    // holds, which proves it is alive.
    if unsafe { libc::kill(pid, libc::SIGTERM) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    // The standard library has no kind for "no such process".
    if error.raw_os_error() == Some(libc::ESRCH) {
        Err(std::io::Error::from(std::io::ErrorKind::NotFound))
    } else {
        Err(error)
    }
}

/// Whether the child `pid` of this process has ended, without reaping it: until it is reaped
/// its number, and the group it leads, cannot be given to another process.
///
/// # Errors
/// [`std::io::ErrorKind::InvalidInput`] for 0, and the system's otherwise, such as when `pid`
/// is no child of this process.
pub fn has_exited(pid: u32) -> std::io::Result<bool> {
    if pid == 0 {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
    }
    // SAFETY: siginfo_t is plain data, and a zero `si_pid` is how "none has ended" is read.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a siginfo_t the call may fill; WNOWAIT leaves the child to be reaped.
    let waited = unsafe {
        libc::waitid(
            libc::P_PID,
            libc::id_t::from(pid),
            &raw mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if waited != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a waitid that succeeded filled the fields of a child's state, or left zero.
    Ok(unsafe { info.si_pid() } != 0)
}

/// The process group of `pid`, which is the id of the process that leads it.
///
/// # Errors
/// [`std::io::ErrorKind::InvalidInput`] for 0, which the system call reads as this process, and
/// the system's error when there is no such process to read.
pub fn group_of(pid: u32) -> std::io::Result<u32> {
    let Ok(pid @ 1..) = libc::pid_t::try_from(pid) else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    // SAFETY: `getpgid` only reads the process table.
    let group = unsafe { libc::getpgid(pid) };
    u32::try_from(group).map_err(|_| std::io::Error::last_os_error())
}

/// Makes the child of `command` the leader of a session of its own, and so of a process group
/// of its own, with no controlling terminal. Do not also give the command a process group: a
/// group leader cannot start a session.
pub fn lead_new_session(command: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::unix::process::CommandExt as _;
    // SAFETY: the closure runs in the forked child before the exec, calls only `setsid`, which
    // is async-signal-safe, and touches no memory of this process.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        })
    }
}

/// Ends `leader`, everything in the process group it leads, and every descendant that left
/// the group. This is the Unix form of `windows::Spawned::kill_tree`.
///
/// A process group is not a process tree: a child that starts its own session (a shell tool, a
/// browser) is outside the group and survives [`signal_group`]. The descendants are read
/// before the group is signalled, because once the leader dies its children are reparented
/// and no longer reachable from it. `leader` has the conditions of [`signal_group`].
pub fn kill_tree(leader: u32) {
    kill_trees(&[leader]);
}

/// [`kill_tree`] for several leaders: the process table is read once for all of them, and every
/// descendant is read before any group is signalled. Reading it once for each leader costs more
/// than the signals do, and seconds for a few hundred of them.
pub fn kill_trees(leaders: &[u32]) {
    // 0 and 1 are never ours, and the descendants of 1 are every process there is.
    let leaders: Vec<u32> = leaders
        .iter()
        .copied()
        .filter(|leader| *leader > 1)
        .collect();
    if leaders.is_empty() {
        return;
    }
    let children = children_by_parent();
    let escaped: Vec<Vec<u32>> = leaders
        .iter()
        .map(|leader| descendants(&children, *leader))
        .collect();
    for (leader, escaped) in leaders.iter().zip(escaped) {
        signal_group(*leader, GroupSignal::Kill);
        for descendant in escaped {
            if let Ok(descendant) = libc::pid_t::try_from(descendant)
                && descendant > 1
            {
                // SAFETY: the pid was read from the process table an instant ago, as a
                // descendant of a child of this process.
                unsafe {
                    libc::kill(descendant, libc::SIGKILL);
                }
            }
        }
    }
}

/// Every running process, by its parent.
fn children_by_parent() -> BTreeMap<u32, Vec<u32>> {
    let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (pid, parent) in parent_links() {
        children.entry(parent).or_default().push(pid);
    }
    children
}

/// Every process that descends from `root` by parent links, excluding `root`.
fn descendants(children: &BTreeMap<u32, Vec<u32>>, root: u32) -> Vec<u32> {
    let mut found = BTreeSet::new();
    let mut pending = vec![root];
    while let Some(parent) = pending.pop() {
        for child in children.get(&parent).into_iter().flatten() {
            if *child != root && found.insert(*child) {
                pending.push(*child);
            }
        }
    }
    found.into_iter().collect()
}

#[cfg(target_os = "macos")]
fn parent_links() -> Vec<(u32, u32)> {
    // SAFETY: a null buffer with size 0 only asks for the number of pids.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let Ok(capacity) = usize::try_from(count) else {
        return Vec::new();
    };
    // Processes may start between the two calls; leave room for them.
    let mut pids = vec![0 as libc::pid_t; capacity + capacity / 4 + 16];
    let size = i32::try_from(pids.len() * std::mem::size_of::<libc::pid_t>()).unwrap_or(i32::MAX);
    // SAFETY: the buffer is `size` bytes of pid_t that the call fills.
    let filled = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
    let Ok(filled) = usize::try_from(filled) else {
        return Vec::new();
    };
    pids.truncate(filled);
    pids.into_iter()
        .filter(|pid| *pid > 0)
        .filter_map(|pid| {
            // ignored: the process may have exited since the listing
            let info = bsd_info(pid).ok()?;
            Some((pid as u32, info.pbi_ppid))
        })
        .collect()
}

/// What the system's process table says of `pid`: its state, its parent and the rest. A process
/// that has ended is not found, although its parent has not collected it.
#[cfg(target_os = "macos")]
pub(super) fn bsd_info(pid: libc::pid_t) -> std::io::Result<libc::proc_bsdinfo> {
    // SAFETY: proc_bsdinfo is plain data that the call fills.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: the buffer is a proc_bsdinfo of `size` bytes.
    let read = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            std::ptr::from_mut(&mut info).cast(),
            size,
        )
    };
    match read {
        _ if read == size => Ok(info),
        // The call worked and gave another record than the one asked for, so it set no error.
        1.. => Err(std::io::ErrorKind::InvalidData.into()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// What `/proc/PID/stat` says of a process after its name: the state, the parent and the rest. The
/// name stands in parentheses and can contain any character, a parenthesis included.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn stat_after_name(pid: u32) -> std::io::Result<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
    stat.rsplit_once(')')
        .map(|(_, after)| after.to_owned())
        .ok_or_else(|| std::io::ErrorKind::InvalidData.into())
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn parent_links() -> Vec<(u32, u32)> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            // ignored: processes exit during the scan, so an entry that cannot be read is skipped
            let pid: u32 = entry.ok()?.file_name().to_str()?.parse().ok()?;
            // ignored: the process may have exited since the listing
            let stat = stat_after_name(pid).ok()?;
            let parent = stat.split_whitespace().nth(1)?.parse().ok()?;
            Some((pid, parent))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        os::unix::process::CommandExt,
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    #[test]
    fn a_process_is_in_the_group_its_leader_names() {
        let _serial = crate::testing::serialize_processes();
        let mut leader = Command::new("sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let group = i32::try_from(leader.id()).unwrap();
        let mut member = Command::new("sleep")
            .arg("30")
            .process_group(group)
            .spawn()
            .unwrap();
        let groups = [leader.id(), member.id()].map(|pid| group_of(pid).unwrap());
        member.kill().unwrap();
        member.wait().unwrap();
        leader.kill().unwrap();
        leader.wait().unwrap();
        assert_eq!(groups, [leader.id(); 2]);
        // A process that ended has no group, and 0 is not this process.
        assert!(group_of(member.id()).is_err());
        assert_eq!(
            group_of(0).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
    }

    fn alive(pid: u32) -> bool {
        // SAFETY: signal 0 only checks that the process exists.
        unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
    }

    fn wait_gone(pid: u32) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if !alive(pid) {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// A shell that leads a group, with one sleeper in the group and one in a session of its own,
    /// and the ids of the two sleepers.
    fn tree_with_an_escaped_child() -> (std::process::Child, [u32; 2]) {
        let mut leader = Command::new("sh")
            .args([
                "-c",
                "sleep 60 & echo $!; perl -MPOSIX -e 'setsid(); exec q(sleep), q(60)' & echo $!; wait",
            ])
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(leader.stdout.take().unwrap()).lines();
        let mut next_pid = || lines.next().unwrap().unwrap().parse::<u32>().unwrap();
        let sleepers = [next_pid(), next_pid()];
        (leader, sleepers)
    }

    #[test]
    fn a_child_that_ended_is_seen_without_being_reaped() {
        let _serial = crate::testing::serialize_processes();
        let mut child = Command::new("sh")
            .args(["-c", "read line"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        assert!(!has_exited(child.id()).unwrap());
        drop(child.stdin.take());
        while !has_exited(child.id()).unwrap() {
            thread::sleep(Duration::from_millis(5));
        }
        // Still there to be reaped, and seen as ended as often as it is asked.
        assert!(has_exited(child.id()).unwrap());
        child.wait().unwrap();
        assert!(has_exited(child.id()).is_err(), "reaped: no child any more");
        assert_eq!(
            has_exited(0).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn kill_tree_ends_the_group_and_a_descendant_that_left_it() {
        let _serial = crate::testing::serialize_processes();
        let (mut leader, [in_group, escaped]) = tree_with_an_escaped_child();
        // Give perl time to leave the group before the tree is read.
        thread::sleep(Duration::from_millis(500));
        assert!(alive(in_group) && alive(escaped));

        kill_tree(leader.id());

        leader.wait().unwrap();
        assert!(wait_gone(in_group), "the process in the group survived");
        assert!(
            wait_gone(escaped),
            "the process that left the group survived"
        );
    }

    #[test]
    fn kill_trees_ends_every_tree_it_is_given_and_refuses_pid_zero_and_one() {
        let _serial = crate::testing::serialize_processes();
        let trees: Vec<_> = (0..3).map(|_| tree_with_an_escaped_child()).collect();
        // Give perl time to leave the groups before the trees are read.
        thread::sleep(Duration::from_millis(500));
        let mut ids: Vec<u32> = trees.iter().map(|(leader, _)| leader.id()).collect();
        ids.extend([0, 1]);

        kill_trees(&ids);

        for (mut leader, sleepers) in trees {
            leader.wait().unwrap();
            for sleeper in sleepers {
                assert!(wait_gone(sleeper), "a process of a tree survived");
            }
        }
    }

    #[test]
    fn the_descendants_of_a_process_are_found_by_parent_links() {
        let _serial = crate::testing::serialize_processes();
        let mut shell = Command::new("sh")
            .args(["-c", "sleep 60 & wait"])
            .spawn()
            .unwrap();
        thread::sleep(Duration::from_millis(300));
        let found = descendants(&children_by_parent(), shell.id());
        for pid in &found {
            // SAFETY: SIGKILL to a process this test just found below its own child.
            unsafe { libc::kill(*pid as libc::pid_t, libc::SIGKILL) };
        }
        shell.kill().unwrap();
        shell.wait().unwrap();
        assert_eq!(found.len(), 1);
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "android")))]
compile_error!("the process tree is read on macOS, Linux and Android only");
