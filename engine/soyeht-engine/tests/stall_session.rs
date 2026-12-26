//! Ten minutes of ordinary use, to compare two builds of the engine on one disk (ADR 0227):
//! twenty shells of which one prints every 20 ms, a person typing in another, an agent that
//! streams, and a client that asks for `engine.status` all the time. It makes no load: it times small
//! flushes of its own on the same disk, which say how busy the disk was. Ignored: it prints, it
//! asserts nothing. `scripts/compare_stalls.sh` runs it for two builds at the same time.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use serde_json::{Value, json};
use std::{
    fs::{self, File},
    os::unix::fs::FileExt,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use support::*;

const SHELLS: usize = 20;
/// A line of a terminal holds 1024 characters on a Mac, so the person ends each long before.
const LETTERS_IN_A_LINE: usize = 40;
/// The usage lines of the engine come once a minute.
const USAGE_AFTER: Duration = Duration::from_secs(65);

fn session_length() -> Duration {
    let seconds = std::env::var("SOYEHT_SESSION_SECONDS").map_or(600, |text| text.parse().unwrap());
    Duration::from_secs(seconds)
}

fn report(name: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |permille: usize| {
        let index = (times.len() * permille / 1000).min(times.len().saturating_sub(1));
        times.get(index).copied().unwrap_or_default().as_secs_f64() * 1e3
    };
    let over = |ms: u64| times.partition_point(|time| *time < Duration::from_millis(ms));
    println!(
        "SESSION {name}: n {} p50 {:.1} p99 {:.1} p999 {:.1} max {:.1} ms; over 100 ms {}, over 500 ms {}, over 1 s {}",
        times.len(),
        at(500),
        at(990),
        at(999),
        at(1000),
        times.len() - over(100),
        times.len() - over(500),
        times.len() - over(1000),
    );
}

/// Does `work` again and again until the end, `pause` apart, on a thread of its own. How long each took.
fn time_each(
    stop: &Arc<AtomicBool>,
    pause: Duration,
    mut work: impl FnMut() + Send + 'static,
) -> thread::JoinHandle<Vec<Duration>> {
    let stop = Arc::clone(stop);
    thread::spawn(move || {
        let mut took = Vec::new();
        while !stop.load(Ordering::SeqCst) {
            let started = Instant::now();
            work();
            took.push(started.elapsed());
            thread::sleep(pause);
        }
        took
    })
}

/// Asks for `engine.status` every 50 ms on a connection of its own.
fn ask_for_status(rig: &Rig, stop: &Arc<AtomicBool>) -> thread::JoinHandle<Vec<Duration>> {
    let mut client = rig.client();
    time_each(stop, Duration::from_millis(50), move || {
        client.call("engine.status", json!({}));
    })
}

/// Types a letter, waits for its echo and pauses, as a person does.
fn type_letters(
    rig: &Rig,
    pane: String,
    stop: &Arc<AtomicBool>,
) -> thread::JoinHandle<Vec<Duration>> {
    let (mut client, mut watcher) = (rig.client(), rig.client());
    let stop = Arc::clone(stop);
    let (info, _) = watcher.tail(&pane);
    let pane_ref = info["binaryPaneRef"].as_u64().unwrap();
    wait_for_shell(&mut client, &mut watcher, &pane, pane_ref);
    settle_shell(&mut watcher, Duration::from_secs(3));
    thread::spawn(move || {
        let mut echoes = Vec::new();
        for key in 0.. {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let target = (pane.as_str(), pane_ref);
            echoes.push(type_letter_and_wait_for_echo(
                &mut client,
                &mut watcher,
                target,
                key,
            ));
            if (key + 1) % LETTERS_IN_A_LINE == 0 {
                client.call(
                    "pane.input",
                    json!({"paneId":pane,"bytes":"DQ==","idempotencyKey":format!("line-{key}")}),
                );
                // What the shell answers has letters too, and none may pass for the next echo.
                settle_shell(&mut watcher, Duration::from_secs(3));
            }
            thread::sleep(Duration::from_millis(150));
        }
        echoes
    })
}

/// Sends the test agent a message each time it has ended the last one: each streams for 3 s.
fn keep_an_agent_streaming(rig: &Rig, stop: &Arc<AtomicBool>) -> thread::JoinHandle<Vec<Duration>> {
    let ((mut client, pane), stop) = (rig.agent(), Arc::clone(stop));
    thread::spawn(move || {
        let mut answers = Vec::new();
        for turn in 0.. {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let started = Instant::now();
            client.call(
                "pane.prompt",
                json!({"paneId":pane,"text":"slow","idempotencyKey":format!("turn-{turn}")}),
            );
            answers.push(started.elapsed());
            wait_until("the agent's turn", || {
                client.pane(&pane)["phrase"] == "Agent turn ended" || stop.load(Ordering::SeqCst)
            });
        }
        answers
    })
}

/// Writes 4 KiB to a file on the disk of the engine and flushes it, four times a second. On a Mac
/// `sync_all` also has the drive empty its cache, which the engine does not ask for.
fn time_the_disk(folder: &Path, stop: &Arc<AtomicBool>) -> thread::JoinHandle<Vec<Duration>> {
    let file = File::create(folder.join("disk-probe")).unwrap();
    let mut written = 0_u8;
    time_each(stop, Duration::from_millis(250), move || {
        written = written.wrapping_add(1);
        file.write_all_at(&[written; 4 << 10], 0).unwrap();
        file.sync_all().unwrap();
    })
}

fn open_shells(client: &mut Client, folder: &Path) -> Vec<String> {
    let (workspace, first) = client.create_in(folder, "shells");
    let mut panes = vec![first];
    for shell in 1..SHELLS {
        let created = client.call(
            "pane.create",
            json!({"workspaceId":workspace,"mode":"terminal","idempotencyKey":format!("shell-{shell}")}),
        );
        panes.push(created["paneId"].as_str().unwrap().to_owned());
    }
    panes
}

/// What the engine's log says of the session: how many holds of the Core lock, or waits for it, took
/// 100 ms or more, and the longest hold. A hold has a line of its own only when it is the first of a
/// run or twice as long as the ones before; the summary of each minute counts the others.
fn print_log(log: &str) {
    let number = |line: &Value, field: &str| -> u64 {
        line[field]
            .as_str()
            .and_then(|text| text.parse().ok())
            .unwrap_or(0)
    };
    let (mut slow, mut longest) = (0, 0);
    for line in log
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
    {
        let event = line["event"].as_str().unwrap_or_default();
        match event {
            "engine.core_lock_slow" => {
                slow += 1;
                longest = longest.max(number(&line, "heldMs"));
            }
            "engine.core_lock_slow_summary" => {
                slow += number(&line, "count");
                longest = longest.max(number(&line, "worstMs"));
            }
            _ => {}
        }
        if event.contains("flush") || event.starts_with("engine.core_lock_") {
            println!("LOG {line}");
        }
    }
    println!(
        "SESSION holds, or waits for the lock, of 100 ms and more: n {slow} longest hold {longest} ms"
    );
}

#[test]
#[ignore = "a measurement, not a check"]
fn ten_minutes_of_use() {
    let rig = Rig::new();
    let mut client = rig.client();
    let panes = open_shells(&mut client, &rig.path);
    let stop = Arc::new(AtomicBool::new(false));
    let agent = keep_an_agent_streaming(&rig, &stop);
    let typist = type_letters(&rig, panes[1].clone(), &stop);
    let ticker = Ticker::start(&rig, &mut client, &panes[0]);
    let status = ask_for_status(&rig, &stop);
    let disk = time_the_disk(&rig.path, &stop);

    let started = Instant::now();
    println!("SESSION begins");
    thread::sleep(session_length());
    let ended = Instant::now();
    let arrivals = ticker.finish();
    stop.store(true, Ordering::SeqCst);
    let inside: Vec<_> = arrivals
        .into_iter()
        .filter(|at| *at >= started && *at <= ended)
        .collect();
    let gaps = inside.windows(2).map(|pair| pair[1] - pair[0]).collect();
    report("gap between the frames of the printing shell", gaps);
    report("key to echo", typist.join().unwrap());
    report(
        "engine.status on another connection",
        status.join().unwrap(),
    );
    report("answer to a message to the agent", agent.join().unwrap());
    report("a flush of 4 KiB on this disk", disk.join().unwrap());
    thread::sleep(USAGE_AFTER);
    print_log(&fs::read_to_string(rig.path.join("engine.log")).unwrap());
}
