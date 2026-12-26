//! What the line promises: the deadline, the refusal while held, what never plays, a close that
//! does not wait, and two threads that do not hold each other.

use super::testing::*;
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

type Opened = Receiver<Result<OpenStream, AudioError>>;

/// Opens on a thread of the test's own, and gives the answer when there is one.
fn open_elsewhere(
    line: &Arc<AudioLine>,
    missing: AudioError,
    name: &'static str,
    calls: &Calls,
    held: Option<Held>,
) -> Opened {
    let (answer, answered) = mpsc::channel();
    let (line, calls) = (Arc::clone(line), calls.clone());
    std::thread::spawn(move || {
        drop(answer.send(open_fake(&line, missing, name, &calls, held)));
    });
    answered
}

fn error_of(answered: &Opened) -> Option<AudioError> {
    answered
        .recv_timeout(patience())
        .expect("an answer to the start")
        .err()
}

/// Lets `stream` go on a thread of its own, so that a close that waits fails the test and does
/// not hang it.
fn let_go(stream: OpenStream) {
    let (closed, close_returned) = mpsc::channel();
    std::thread::spawn(move || {
        drop(stream);
        closed.send(()).ok();
    });
    close_returned
        .recv_timeout(patience())
        .expect("closing returns while the system holds the close");
}

/// Opens a stream whose close the system holds, and lets it go.
fn close_that_is_held(line: &Arc<AudioLine>, missing: AudioError, calls: &Calls, held: Held) {
    let made = calls.clone();
    let stream = line
        .open(
            missing,
            || true,
            move || Ok(FakeStream::new("held", &made).holding_its_close(Some(held))),
            |_| Ok(()),
        )
        .unwrap();
    let_go(stream);
}

#[test]
fn a_held_open_is_answered_at_the_deadline_and_what_comes_late_never_plays() {
    for (missing, name) in [(AudioError::NoInput, "mic"), (AudioError::NoOutput, "out")] {
        let (line, clock) = line();
        let calls = Calls::default();
        let (system, held) = hold();
        let answered = open_elsewhere(&line, missing, name, &calls, Some(held));
        system.entered();
        let start = clock.next();
        assert_eq!(start.limit, Duration::from_millis(VOICE_START_DEADLINE_MS));
        assert!(answered.try_recv().is_err(), "answered before the deadline");
        start.expire();
        assert_eq!(error_of(&answered), Some(missing));
        system.release();
        idle(&line);
        assert_eq!(
            calls.all(),
            [format!("make {name}"), format!("close {name}")]
        );
    }
}

#[test]
fn a_held_close_holds_neither_the_one_who_closes_nor_the_next_start() {
    let (line, clock) = line();
    let calls = Calls::default();
    let (system, held) = hold();
    close_that_is_held(&line, AudioError::NoOutput, &calls, held);
    clock.next();
    system.entered();
    let answered = open_elsewhere(&line, AudioError::NoOutput, "out", &calls, None);
    clock.next().expire();
    assert_eq!(error_of(&answered), Some(AudioError::NoOutput));
    system.release();
    idle(&line);
    // The start that waited behind the close was given up before its turn: never made.
    assert_eq!(calls.all(), ["close held"]);
}

#[test]
fn a_microphone_that_runs_closes_though_the_system_holds_another_as_it_opens() {
    let (line, clock) = line();
    let calls = Calls::default();
    let running = open_fake(&line, AudioError::NoInput, "mic", &calls, None).unwrap();
    clock.next();
    // Another pane's microphone, which the system holds as it opens.
    let (system, held) = hold();
    let other = open_elsewhere(&line, AudioError::NoInput, "other", &calls, Some(held));
    system.entered();
    drop(running);
    eventually(|| calls.count("close mic") == 1);
    clock.next().expire();
    assert_eq!(error_of(&other), Some(AudioError::NoInput));
    system.release();
}

#[test]
fn a_held_loudspeaker_does_not_keep_the_microphone_from_closing() {
    let (line, clock) = line();
    let calls = Calls::default();
    let microphone = open_fake(&line, AudioError::NoInput, "mic", &calls, None).unwrap();
    clock.next();
    // Held while it opens, and then while it closes.
    let (opening, held) = hold();
    let answered = open_elsewhere(&line, AudioError::NoOutput, "out", &calls, Some(held));
    opening.entered();
    drop(microphone);
    eventually(|| calls.count("close mic") == 1);
    clock.next().expire();
    assert_eq!(error_of(&answered), Some(AudioError::NoOutput));
    opening.release();
    idle(&line);
    let microphone = open_fake(&line, AudioError::NoInput, "mic", &calls, None).unwrap();
    clock.next();
    let (closing, held) = hold();
    close_that_is_held(&line, AudioError::NoOutput, &calls, held);
    closing.entered();
    drop(microphone);
    eventually(|| calls.count("close mic") == 2);
    closing.release();
}

#[test]
fn retries_while_a_call_is_held_reach_no_thread_of_either_device_and_add_none() {
    let (line, clock) = line();
    let calls = Calls::default();
    let threads = Threads::default();
    let (system, held) = hold();
    let first = open_elsewhere(&line, AudioError::NoInput, "mic", &calls, Some(held));
    system.entered();
    clock.next().expire();
    assert_eq!(error_of(&first), Some(AudioError::NoInput));
    for _ in 0..10 {
        for missing in [AudioError::NoInput, AudioError::NoOutput] {
            let again = threads.open(&line, missing);
            assert_eq!(again.err(), Some(missing));
        }
    }
    assert!(clock.none(), "a refused start waited for the system");
    assert!(
        threads.seen().is_empty(),
        "a refused start reached a thread"
    );
    assert_eq!(streams(&line), 0, "a refused start made a thread");
    assert_eq!(calls.all(), ["make mic"]);
    system.release();
    idle(&line);
    // The system let go: the next starts are ordinary ones, on one thread for each device.
    for _ in 0..10 {
        for missing in [AudioError::NoInput, AudioError::NoOutput] {
            assert!(threads.open(&line, missing).is_ok());
        }
    }
    let seen = threads.seen();
    assert_eq!(seen.len(), 2, "{seen:?}");
}

#[test]
fn ten_rounds_of_opening_and_stopping_leave_no_stream_thread() {
    let (line, _clock) = line();
    let calls = Calls::default();
    for _ in 0..10 {
        let microphone = open_fake(&line, AudioError::NoInput, "mic", &calls, None).unwrap();
        let speaker = open_fake(&line, AudioError::NoOutput, "out", &calls, None).unwrap();
        assert_eq!(streams(&line), 2);
        drop((microphone, speaker));
        idle(&line);
    }
    assert_eq!(streams(&line), 0);
    assert_eq!(calls.count("close mic"), 10);
    assert_eq!(calls.count("close out"), 10);
}

#[test]
fn letting_go_of_everything_waits_for_no_call_that_the_system_holds() {
    let (line, clock) = line();
    let made = Calls::default();
    let (closing, held) = hold();
    let calls = made.clone();
    let stream = line
        .open(
            AudioError::NoOutput,
            || true,
            move || Ok(FakeStream::new("out", &calls).holding_its_close(Some(held))),
            |_| Ok(()),
        )
        .unwrap();
    clock.next();
    let (opening, held) = hold();
    let other = open_elsewhere(&line, AudioError::NoInput, "mic", &made, Some(held));
    opening.entered();
    clock.next().expire();
    assert_eq!(error_of(&other), Some(AudioError::NoInput));
    // As at quit: the streams and the line are let go of, and no thread of theirs is waited for.
    let (gone, went) = mpsc::channel();
    std::thread::spawn(move || {
        drop(stream);
        drop(line);
        gone.send(()).ok();
    });
    went.recv_timeout(patience()).expect("quit goes on");
    closing.release();
    opening.release();
}

#[test]
fn a_start_given_up_before_its_turn_never_reaches_the_system() {
    let (line, clock) = line();
    let calls = Calls::default();
    let (system, held) = hold();
    let first = open_elsewhere(&line, AudioError::NoInput, "first", &calls, Some(held));
    system.entered();
    // The first is still within its deadline, so the second waits its turn behind it.
    let waiting = clock.next();
    let second = open_elsewhere(&line, AudioError::NoInput, "second", &calls, None);
    clock.next().expire();
    assert_eq!(error_of(&second), Some(AudioError::NoInput));
    system.release();
    let first = first.recv_timeout(patience()).unwrap();
    assert!(first.is_ok());
    drop(waiting);
    idle(&line);
    assert_eq!(calls.count("make second"), 0);
}

#[test]
fn a_start_taken_back_while_the_system_has_it_never_plays() {
    let (line, _clock) = line();
    let calls = Calls::default();
    let (system, held) = hold();
    let wanted = Arc::new(AtomicBool::new(true));
    let asked = Arc::clone(&wanted);
    let (answer, answered) = mpsc::channel();
    let (opening, made) = (Arc::clone(&line), calls.clone());
    std::thread::spawn(move || {
        let played = made.clone();
        drop(answer.send(opening.open(
            AudioError::NoInput,
            move || asked.load(Ordering::Relaxed),
            move || {
                held.wait();
                Ok(FakeStream::new("mic", &made))
            },
            move |_| {
                played.note("play mic");
                Ok(())
            },
        )));
    });
    system.entered();
    wanted.store(false, Ordering::Relaxed);
    system.release();
    assert!(answered.recv_timeout(patience()).unwrap().is_ok());
    idle(&line);
    assert_eq!(calls.count("play mic"), 0);
    // Taken back before its turn: not even made.
    let refused = line.open::<()>(AudioError::NoInput, || false, || panic!("made"), |_| Ok(()));
    assert!(refused.is_ok());
}

#[test]
fn an_answer_that_comes_as_the_deadline_passes_is_taken() {
    let line = line_that_is_late_to_look();
    let calls = Calls::default();
    let opened = open_fake(&line, AudioError::NoInput, "mic", &calls, None);
    assert!(opened.is_ok());
    idle(&line);
    assert_eq!(calls.all(), ["make mic", "play mic"]);
}

#[test]
fn a_stream_is_closed_before_the_next_one_of_its_device_is_made() {
    let (line, clock) = line();
    let calls = Calls::default();
    let made = calls.clone();
    let (closing, held) = hold();
    let first = line
        .open(
            AudioError::NoInput,
            || true,
            move || {
                made.note("make a");
                let closed = made.clone();
                Ok(FakeStream::new("a", &made)
                    .holding_its_close(Some(held))
                    .on_close(move || closed.note("closed a")))
            },
            |_| Ok(()),
        )
        .unwrap();
    clock.next();
    let_go(first);
    closing.entered();
    let second = open_elsewhere(&line, AudioError::NoInput, "b", &calls, None);
    // It waits its turn behind the close: the test lets no deadline pass.
    let _waiting = clock.next();
    assert_eq!(calls.count("make b"), 0);
    closing.release();
    let second = second.recv_timeout(patience()).expect("an answer");
    assert_eq!(
        calls.all(),
        ["make a", "close a", "closed a", "make b", "play b"]
    );
    drop(second);
}

#[test]
fn a_call_that_fails_or_panics_says_so_and_the_line_goes_on() {
    let (line, _clock) = line();
    let start = |make: fn() -> Result<(), AudioError>| {
        line.open(AudioError::NoInput, || true, make, |_| Ok(()))
            .err()
    };
    assert_eq!(start(|| Err(AudioError::Denied)), Some(AudioError::Denied));
    assert_eq!(start(|| panic!("a system call")), Some(AudioError::Open));
    assert_eq!(start(|| Ok(())), None);
}
