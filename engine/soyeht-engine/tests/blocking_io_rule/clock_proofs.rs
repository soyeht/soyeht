//! A test that shows a call did not wait by comparing a wall clock with a fake that sleeps fails
//! whenever a loaded host stalls for that long, with no fault in the engine. Such a test holds
//! its double at `test_panes::Gate` instead, and the call returns while the gate is closed.
//!
//! So every upper bound on an elapsed time in a test of the engine is listed here: `elapsed() <`
//! and `elapsed() <=` whatever stands to the right, and the same two on a name that the function
//! bound with `let name = since.elapsed();`. It does not see a comparison written the other way
//! round (`bound > elapsed`), one on a number taken from the time (`.as_millis() <`), a deadline
//! made with `Instant`, a time that comes through a return, a field or a helper, a test outside
//! `soyeht-engine/src`, or an indented test module inside production code.

use super::{engine_root, is_test_module, rust_files, shipped, test_modules};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

/// A file under `src`, a function of it, how many bounds it has, and why they are listed.
type Listed = (&'static str, &'static str, usize, &'static str);

/// The bounds that are owed, each with what removes it. The list only shrinks.
const LEFT: &[Listed] = &[
    (
        "agents/environment/cache.rs",
        "a_refresh_leaves_readers_the_previous_path_until_the_shell_answers",
        1,
        "a follow-up that drops it: a reader that waited would never return, since the shell \
         answers only after the reader, so the bound finds nothing and can fail on a stalled host",
    ),
    (
        "agents/idle.rs",
        "a_slow_supervisor_does_not_hold_the_tick_of_an_agent",
        2,
        "a follow-up that holds the stand-in at a gate: the time is what shows the tick did not \
         wait",
    ),
    (
        "agents/recovery.rs",
        "the_requests_a_gap_hides_are_read_off_the_lock",
        1,
        "a follow-up that holds the stand-in at a gate",
    ),
    (
        "keep_awake/tests.rs",
        "the_end_of_the_engine_does_not_wait_for_a_system_that_is_slow_to_let_go",
        1,
        "pull request #676, which rewrites it",
    ),
    (
        "last_follow_ups.rs",
        "a_supervisor_that_does_not_answer_holds_the_exit_for_one_bound_not_one_a_round",
        1,
        "a follow-up that loosens it: the exit is bounded in time, but 500 ms of slack fails on a \
         stalled host, and a supervisor that takes 8 s leaves room for more",
    ),
    (
        "supervisor_handle/tests.rs",
        "a_call_that_times_out_breaks_the_handle_and_no_late_answer_is_read_as_another",
        2,
        "pull request #636, which rewrites it",
    ),
    (
        "supervisor_handle/tests.rs",
        "a_slow_supervisor_holds_up_neither_the_tick_nor_a_request_that_does_not_need_it",
        3,
        "pull request #636, which rewrites it",
    ),
    (
        "supervisor_handle/tests.rs",
        "a_turn_that_never_ran_does_not_hold_the_ones_after_it",
        1,
        "pull request #636, which rewrites it",
    ),
    (
        "supervisor_handle/tests.rs",
        "an_input_job_waits_for_the_supervisor_off_the_lock_after_the_sends_ahead_of_it",
        1,
        "pull request #636, which rewrites it",
    ),
    (
        "supervisor_handle/tests.rs",
        "the_tick_drops_a_broken_link_at_once_and_a_request_under_the_lock_fails_fast",
        1,
        "pull request #636, which rewrites it",
    ),
    (
        "supervisor_handle/tests.rs",
        "typing_does_not_wait_for_a_free_worker",
        1,
        "a follow-up that holds the workers at a gate: the bound is what shows the input did not \
         wait for one",
    ),
];

/// The bounds that stay: they only end a wait that would not end, or the time is what the test
/// is about, with room for a stalled host.
const KEPT: &[Listed] = &[
    (
        "agents/environment/probe.rs",
        "a_background_stdout_holder_cannot_extend_the_probe_deadline",
        1,
        "the time is the property: a program holds the shell's output for 30 s and the probe ends \
         at its own deadline of 3 s",
    ),
    (
        "avatars/build/frames.rs",
        "a_program_runs_no_longer_than_the_time_the_job_has_left",
        1,
        "the time is the property: the program would run 30 s and the job has 1 s left",
    ),
    (
        "pairing/peer_tests/revoked_tests.rs",
        "a_device_that_never_reads_its_answer_loses_the_connection_at_the_deadline",
        1,
        "the clock is tokio's and paused: it measures the 5 s deadline of the last frame, not the \
         host",
    ),
    (
        "terminal_status/tests/answers.rs",
        "apply_until",
        1,
        "it only ends a wait for work that never comes",
    ),
    (
        "usage/terminal.rs",
        "a_lock_left_by_a_session_that_ended_blocks_nobody",
        1,
        "the time is the property: a lock that no process holds does not delay the session",
    ),
    (
        "usage/terminal.rs",
        "a_session_is_driven_and_leaves_nothing_behind",
        1,
        "the time is the property: the program stays 30 s after its panel, and the session stops \
         it instead of waiting for it",
    ),
    (
        "usage/terminal.rs",
        "assert_a_panic_still_stops_the_child",
        1,
        "the time is the property: a panic ends the session before its limit of 10 s and the \
         program's 30 s",
    ),
];

/// The name of the function `line` begins, if it begins one.
fn function_name(line: &str) -> Option<&str> {
    let (before, after) = line.split_once("fn ")?;
    before
        .split_whitespace()
        .all(|word| word == "async" || word.starts_with("pub"))
        .then(|| after.split(['(', '<']).next())?
}

fn in_a_name(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// How many times `code` asks whether `value` is less than something, or at most something.
fn upper_bounds(code: &str, value: &str) -> usize {
    [" < ", " <= "]
        .iter()
        .map(|less| {
            code.match_indices(&format!("{value}{less}"))
                .filter(|(at, _)| !code[..*at].ends_with(in_a_name))
                .count()
        })
        .sum()
}

/// The names `code` gives to an elapsed time, as `let name = since.elapsed();` does.
fn elapsed_names(code: &str) -> BTreeSet<&str> {
    code.split(';')
        .filter_map(|statement| statement.strip_suffix(".elapsed()")?.rsplit_once("let "))
        .filter_map(|(_, binding)| {
            let binding = binding.strip_prefix("mut ").unwrap_or(binding);
            binding.split(|c| !in_a_name(c)).next()
        })
        .filter(|name| !name.is_empty())
        .collect()
}

/// The functions of `test_code` that bound an elapsed time, each with how many times. Line breaks
/// do not hide a bound, and a comment line does not make one.
fn clock_bounds(test_code: &str) -> Vec<(&str, usize)> {
    let mut functions = vec![("", String::new())];
    let lines = test_code.lines().map(str::trim_start);
    for line in lines.filter(|line| !line.starts_with("//")) {
        if let Some(name) = function_name(line) {
            functions.push((name, String::new()));
        }
        if let Some((_, code)) = functions.last_mut() {
            for word in line.split_whitespace() {
                code.push_str(word);
                code.push(' ');
            }
        }
    }
    functions
        .iter()
        .map(|(name, code)| {
            // The words are one space apart, so a binding over two lines ends in ` .elapsed()`.
            let named = elapsed_names(code)
                .iter()
                .map(|bound_to| upper_bounds(code, bound_to))
                .sum::<usize>();
            (*name, upper_bounds(code, "elapsed()") + named)
        })
        .filter(|(_, bounds)| *bounds > 0)
        .collect()
}

#[test]
fn every_upper_bound_on_an_elapsed_time_in_an_engine_test_is_listed() {
    let sources = engine_root().join("soyeht-engine").join("src");
    let mut files = Vec::new();
    rust_files(&sources, &mut files);
    let test_modules = test_modules(&files);
    let mut found = BTreeMap::new();
    for file in &files {
        let source = fs::read_to_string(file).unwrap();
        let test_code = if is_test_module(file, &test_modules) {
            &source
        } else {
            &source[shipped(&source).len()..]
        };
        let relative = file.strip_prefix(&sources).unwrap().to_string_lossy();
        let relative = relative.replace('\\', "/");
        for (function, bounds) in clock_bounds(test_code) {
            *found
                .entry((relative.clone(), function.to_owned()))
                .or_insert(0) += bounds;
        }
    }
    let listed: BTreeMap<_, _> = LEFT
        .iter()
        .chain(KEPT)
        .map(|(file, function, bounds, _)| (((*file).to_owned(), (*function).to_owned()), *bounds))
        .collect();
    assert_eq!(listed.len(), LEFT.len() + KEPT.len(), "listed twice");
    assert_eq!(
        found, listed,
        "a test of soyeht-engine bounds an elapsed time and is not listed, or a listed bound is no \
         longer there. To show that a call did not wait, hold the double at test_panes::Gate and \
         let the call return while the gate is closed. Remove the entry of a bound that is gone"
    );
}

#[test]
fn the_clock_rule_counts_what_it_says_it_counts() {
    let code = "fn one_line() { assert!(t.elapsed() < Duration::from_millis(1)); }\n\
        async fn split_over_lines<T>() {\n\
        assert!(t.elapsed()\n\
        <= std::time::Duration::from_millis(1));\n\
        }\n\
        // t.elapsed() < Duration::from_millis(1)\n\
        fn bounds_that_are_not_milliseconds() {\n\
        assert!(t.elapsed() < delay);\n\
        assert!(t.elapsed() < Duration::from_secs(30), \"never\");\n\
        }\n\
        fn through_a_name() {\n\
        let waited = started\n\
        .elapsed();\n\
        let mut tick: Duration = t.elapsed();\n\
        assert!(waited < SLOW / 3);\n\
        assert!(tick <= bound);\n\
        assert!(unwaited < bound);\n\
        }\n\
        fn what_it_does_not_see() {\n\
        assert!(t.elapsed() >= delay);\n\
        assert!(bound > t.elapsed());\n\
        assert!(t.elapsed().as_millis() < 5);\n\
        let (reply, took) = timed(t);\n\
        assert!(took < bound);\n\
        }\n";
    assert_eq!(
        clock_bounds(code),
        [
            ("one_line", 1),
            ("split_over_lines", 1),
            ("bounds_that_are_not_milliseconds", 2),
            ("through_a_name", 2),
        ]
    );
}
