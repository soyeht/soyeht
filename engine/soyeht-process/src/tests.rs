use super::*;
use soyeht_platform::testing::is_running;
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// The test executable doubles as the helper program the tests run, so they behave the
/// same on every system: `HELPER_MODE` selects what the helper does (see [`helper`]).
const HELPER_MODE: &str = "SOYEHT_PROCESS_TEST_HELPER";

fn helper_command(mode: &str) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args(["--exact", "tests::helper", "--nocapture"])
        .env(HELPER_MODE, mode);
    command
}

/// Does nothing in a normal test run. As a helper it plays the program that a test runs.
#[test]
fn helper() {
    let Ok(mode) = env::var(HELPER_MODE) else {
        return;
    };
    let (mode, argument) = mode.split_once(':').unwrap_or((&mode, ""));
    match mode {
        "emit" => {
            print!("out");
            eprint!("err");
            std::process::exit(3);
        }
        "flood" => {
            print!("{}", "x".repeat(100_000));
        }
        "stderr-flood" => {
            print!("ok");
            eprint!("{}", "e".repeat(40_000));
        }
        // Starts a sleeping descendant, records its pid, and waits for it.
        "hang" => {
            let mut descendant = helper_command("sleep").spawn().unwrap();
            fs::write(argument, descendant.id().to_string()).unwrap();
            descendant.wait().unwrap();
        }
        "sleep" => thread::sleep(Duration::from_secs(30)),
        // Plays the engine: runs a command that hangs, until the test kills it.
        "starter" => {
            let command = helper_command(&format!("hang:{argument}"));
            drop(run(command, Limits::new(Duration::from_secs(30), 1024)));
        }
        // The same with a shell script, leading a group or a session.
        #[cfg(unix)]
        "shell" | "session-shell" => {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", argument]);
            let limits = Limits::new(Duration::from_secs(30), 1024);
            drop(match mode {
                "shell" => run(command, limits),
                _ => run_in_new_session(command, limits),
            });
        }
        #[cfg(unix)]
        "leads-session" => {
            // SAFETY: identity-only calls.
            print!("{}", unsafe { libc::getsid(0) == libc::getpid() });
        }
        // Leaves a sleeping background process behind and ends at once.
        "detach" => {
            let descendant = helper_command("sleep").spawn().unwrap();
            fs::write(argument, descendant.id().to_string()).unwrap();
            // Only its pid matters: the test ends it.
            std::mem::forget(descendant);
        }
        // Writes what arrives on standard input back to standard output.
        "echo" => {
            let mut input = Vec::new();
            io::stdin().read_to_end(&mut input).unwrap();
            io::stdout().write_all(&input).unwrap();
        }
        _ => {}
    }
}

fn scratch(label: &str) -> PathBuf {
    env::temp_dir().join(format!("soyeht-process-{label}-{}", std::process::id()))
}

#[cfg(unix)]
fn end_process(pid: u32) {
    // SAFETY: the pid is a sleeping helper this test started and still owns.
    unsafe { libc::kill(pid.try_into().unwrap(), libc::SIGKILL) };
}

#[cfg(windows)]
fn end_process(pid: u32) {
    Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .output()
        .unwrap();
}

fn read_pid(file: &Path) -> u32 {
    fs::read_to_string(file).unwrap().trim().parse().unwrap()
}

#[test]
fn a_command_returns_its_status_and_both_streams() {
    let output = run(
        helper_command("emit"),
        Limits::new(Duration::from_secs(30), 8192),
    )
    .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert!(!output.success());
    // The test harness prints its own lines around the helper's.
    assert!(String::from_utf8_lossy(&output.stdout).contains("out"));
    assert!(output.stderr_text().contains("err"));
}

#[test]
fn a_hung_command_is_killed_with_its_descendants_and_reported() {
    let pidfile = scratch("hung");
    let _ = fs::remove_file(&pidfile);
    let started = Instant::now();
    // Long enough for a loaded host to start the helper and its descendant.
    let error = run(
        helper_command(&format!("hang:{}", pidfile.display())),
        Limits::new(Duration::from_secs(5), 8192),
    )
    .unwrap_err();
    let elapsed = started.elapsed();
    assert!(error.timed_out(), "{error}");
    assert!(
        error.to_string().contains("timed out after 5000 ms"),
        "{error}"
    );
    // The deadline plus the pipe grace bounds the call, far below the
    // 30 s the descendant would have slept.
    assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");
    let descendant = read_pid(&pidfile);
    let deadline = Instant::now() + Duration::from_secs(10);
    while is_running(descendant).unwrap() {
        assert!(
            Instant::now() < deadline,
            "descendant {descendant} survived"
        );
        thread::sleep(Duration::from_millis(10));
    }
    fs::remove_file(pidfile).unwrap();
}

/// Looks every few milliseconds until `done`; false once `deadline` passed.
fn holds_by(deadline: Instant, mut done: impl FnMut() -> bool) -> bool {
    while !done() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
}

/// Starts a helper in `mode`, waits until the command it runs has written a pid to `pidfile`,
/// kills the helper as a crash would, and returns that pid.
fn kill_starter_once_written(mode: &str, pidfile: &Path) -> u32 {
    let _ = fs::remove_file(pidfile);
    let mut command = helper_command(mode);
    command.stdout(std::process::Stdio::null());
    let mut starter = starting("helper", || command.spawn()).unwrap().unwrap();
    let mut pid = None;
    let started = holds_by(Instant::now() + Duration::from_secs(30), || {
        // ignored: the file is not there, or not written whole, until the command runs.
        pid = fs::read_to_string(pidfile)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok());
        pid.is_some()
    });
    assert!(started, "the command did not start");
    starter.kill().unwrap();
    starter.wait().unwrap();
    fs::remove_file(pidfile).unwrap();
    pid.unwrap()
}

fn assert_ends(pid: u32) {
    if !holds_by(Instant::now() + Duration::from_secs(30), || {
        !is_running(pid).unwrap()
    }) {
        end_process(pid);
        panic!("process {pid} outlived the killed starter");
    }
}

#[test]
fn a_command_that_runs_when_its_starter_is_killed_does_not_outlive_it() {
    let pidfile = scratch("orphaned");
    let mode = format!("starter:{}", pidfile.display());
    assert_ends(kill_starter_once_written(&mode, &pidfile));
}

#[cfg(unix)]
#[test]
fn a_command_whose_starter_is_killed_is_asked_to_stop_and_has_time_to_clean_up() {
    let pidfile = scratch("cleanup");
    let cleaned = scratch("cleaned");
    let _ = fs::remove_file(&cleaned);
    // The cleanup takes a while, as removing a lock or a half-made folder may.
    let script = format!(
        "trap 'sleep 0.3; echo done > \'{}\'; exit 0' TERM; sleep 30 & echo $$ > '{}'; wait",
        cleaned.display(),
        pidfile.display()
    );
    let leader = kill_starter_once_written(&format!("shell:{script}"), &pidfile);
    assert_ends(leader);
    assert!(
        cleaned.exists(),
        "the command was killed before it cleaned up"
    );
    fs::remove_file(cleaned).unwrap();
}

#[cfg(unix)]
#[test]
fn a_command_that_ignores_the_request_to_stop_is_killed_and_so_is_one_in_its_own_session() {
    for (mode, label) in [("shell", "deaf"), ("session-shell", "deaf-session")] {
        let pidfile = scratch(label);
        // What is ignored is ignored by what the shell starts.
        let script = format!(
            "trap '' TERM; sleep 30 & echo $! > '{}'; wait",
            pidfile.display()
        );
        assert_ends(kill_starter_once_written(
            &format!("{mode}:{script}"),
            &pidfile,
        ));
    }
}

#[cfg(unix)]
#[test]
fn a_command_in_a_new_session_leads_it() {
    let limits = Limits::new(Duration::from_secs(30), 8192);
    let inside = run_in_new_session(helper_command("leads-session"), limits).unwrap();
    assert!(String::from_utf8_lossy(&inside.stdout).contains("true"));
    let beside = run(helper_command("leads-session"), limits).unwrap();
    assert!(String::from_utf8_lossy(&beside.stdout).contains("false"));
}

#[test]
fn a_command_that_finishes_leaves_its_background_process_running() {
    let pidfile = scratch("detached");
    let _ = fs::remove_file(&pidfile);
    let mut running = starting("helper", || {
        Running::spawn(
            helper_command(&format!("detach:{}", pidfile.display())),
            false,
            Leads::Group,
        )
    })
    .unwrap()
    .unwrap();
    // The pipes stay open so the helper never fails writing to them.
    let _streams = running.take_streams();
    let deadline = Instant::now() + Duration::from_secs(30);
    while running.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "the helper did not finish");
        thread::sleep(Duration::from_millis(10));
    }
    running.release();
    drop(running);
    // Dropping the last handle would end the job's processes if it were not released.
    thread::sleep(Duration::from_millis(500));
    let descendant = read_pid(&pidfile);
    let survived = is_running(descendant).unwrap();
    end_process(descendant);
    fs::remove_file(pidfile).unwrap();
    assert!(
        survived,
        "the background process was ended with the command"
    );
}

#[test]
fn output_over_budget_is_drained_and_reported() {
    let error = run(
        helper_command("flood"),
        Limits::new(Duration::from_secs(30), 1024),
    )
    .unwrap_err();
    assert!(matches!(error, Error::OutputTooLarge { .. }), "{error}");
}

#[test]
fn stderr_over_budget_is_truncated_and_drained_without_failing() {
    let output = run(
        helper_command("stderr-flood"),
        Limits::new(Duration::from_secs(30), 8192),
    )
    .unwrap();
    assert!(output.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("ok"));
    assert_eq!(output.stderr.len(), STDERR_BYTES);
}

#[test]
fn input_reaches_the_command_and_a_command_that_ignores_it_is_not_stalled() {
    let echoed = run_with_input(
        helper_command("echo"),
        b"config".to_vec(),
        Limits::new(Duration::from_secs(30), 8192),
    )
    .unwrap();
    assert!(String::from_utf8_lossy(&echoed.stdout).contains("config"));
    // Larger than a pipe buffer, and never read: the writer must not hold the call.
    let started = Instant::now();
    let ignored = run_with_input(
        helper_command("quiet"),
        vec![b'x'; 1 << 20],
        Limits::new(Duration::from_secs(30), 8192),
    )
    .unwrap();
    assert!(ignored.success());
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_command_that_never_reads_its_input_times_out_instead_of_hanging() {
    let error = run_with_input(
        helper_command("sleep"),
        vec![b'x'; 1 << 20],
        Limits::new(Duration::from_secs(2), 8192),
    )
    .unwrap_err();
    assert!(error.timed_out(), "{error}");
}

#[test]
fn a_thread_holding_the_core_lock_cannot_start_a_command() {
    {
        let _held = forbid("Core");
        assert_eq!(forbidden(), Some("Core"));
        let error = run(
            helper_command("quiet"),
            Limits::new(Duration::from_secs(30), 8192),
        )
        .unwrap_err();
        assert!(
            matches!(error, Error::UnderLock { holder: "Core", .. }),
            "{error}"
        );
    }
    assert_eq!(forbidden(), None);
    assert!(
        run(
            helper_command("quiet"),
            Limits::new(Duration::from_secs(30), 8192)
        )
        .unwrap()
        .success()
    );
}

#[test]
fn a_thread_holding_the_core_lock_cannot_queue_a_start() {
    let _held = forbid("Core");
    let error = starting("helper", || ()).unwrap_err();
    assert!(
        matches!(error, Error::UnderLock { holder: "Core", .. }),
        "{error}"
    );
}

#[test]
fn commands_started_together_all_finish_and_none_reports_a_timeout() {
    let runners: Vec<_> = (0..8)
        .map(|_| {
            thread::spawn(|| {
                (0..3)
                    .map(|_| {
                        run(
                            helper_command("emit"),
                            Limits::new(Duration::from_secs(60), 8192),
                        )
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    for runner in runners {
        for result in runner.join().unwrap() {
            let output = result.unwrap();
            assert_eq!(output.status.code(), Some(3));
            assert!(String::from_utf8_lossy(&output.stdout).contains("out"));
            assert!(output.stderr_text().contains("err"));
        }
    }
}

#[test]
fn the_time_a_command_queues_behind_other_starts_counts_against_its_timeout() {
    let (held, holding) = mpsc::channel();
    let blocker = thread::spawn(move || {
        starting("helper", || {
            held.send(()).unwrap();
            thread::sleep(Duration::from_secs(3));
        })
        .unwrap();
    });
    holding.recv().unwrap();
    let started = Instant::now();
    let error = run(
        helper_command("quiet"),
        Limits::new(Duration::from_millis(200), 8192),
    )
    .unwrap_err();
    assert!(error.timed_out(), "{error}");
    // It gave up at its own deadline instead of waiting out the start in front of it.
    assert!(started.elapsed() < Duration::from_millis(2500), "{error}");
    blocker.join().unwrap();
}

fn fresh_scratch(label: &str) -> PathBuf {
    let path = scratch(label);
    // ignored: a previous run may not have left a file to remove.
    let _ = fs::remove_file(&path);
    path
}

fn end_detached(pidfile: &Path) {
    if let Ok(text) = fs::read_to_string(pidfile)
        && let Ok(pid) = text.trim().parse::<u32>()
    {
        end_process(pid);
    }
    // ignored: the scratch file may not exist if the helper did not reach its write.
    let _ = fs::remove_file(pidfile);
}

#[test]
fn a_command_that_exits_with_open_streams_reports_a_read_timeout_not_a_kill() {
    let pidfile = fresh_scratch("open-streams");
    let error = run(
        helper_command(&format!("detach:{}", pidfile.display())),
        Limits::new(Duration::from_secs(30), 8192),
    )
    .unwrap_err();
    end_detached(&pidfile);
    assert!(
        matches!(&error, Error::Read { source, .. } if source.kind() == io::ErrorKind::TimedOut),
        "{error}"
    );
    assert!(!error.timed_out(), "{error}");
    assert!(!error.to_string().contains("killed"), "{error}");
}

#[test]
fn cancelling_while_awaiting_open_streams_returns_cancelled_promptly() {
    let pidfile = fresh_scratch("cancel-streams");
    let cancelled = Arc::new(AtomicBool::new(false));
    let trigger = Arc::clone(&cancelled);
    let watch = pidfile.clone();
    let canceller = thread::spawn(move || {
        holds_by(Instant::now() + Duration::from_secs(30), || watch.exists());
        thread::sleep(Duration::from_millis(50));
        trigger.store(true, Ordering::Release);
    });
    // Longer than the process that holds the streams lives: only the cancel ends the wait.
    let mut limits = Limits::new(Duration::from_secs(120), 8192);
    limits.streams_until_timeout = true;
    let error = with_cancel(
        move || cancelled.load(Ordering::Acquire),
        || {
            run(
                helper_command(&format!("detach:{}", pidfile.display())),
                limits,
            )
        },
    )
    .unwrap_err();
    canceller.join().unwrap();
    end_detached(&pidfile);
    assert!(matches!(error, Error::Cancelled { .. }), "{error}");
}
