//! A test that shows a call did not wait by comparing a wall clock with a fake that sleeps fails
//! whenever a loaded host stalls for that long, with no fault in the engine. Such a test holds
//! its double at `test_panes::Gate` instead, and the call returns while the gate is closed.

use super::{engine_root, is_test_module, rust_files, shipped, test_modules};
use std::{fs, iter};

/// The comparisons that are left, one entry each, by file and test, with what removes it. The
/// list only shrinks.
const LEFT: &[(&str, &str, &str)] = &[
    (
        "agents/recovery.rs",
        "the_requests_a_gap_hides_are_read_off_the_lock",
        "a follow-up that gives it a gate, after pull requests #639 and #653 on this file",
    ),
    (
        "keep_awake/tests.rs",
        "the_end_of_the_engine_does_not_wait_for_a_system_that_is_slow_to_let_go",
        "pull request #676, which rewrites it",
    ),
    (
        "supervisor_handle/tests.rs",
        "a_call_that_times_out_breaks_the_handle_and_no_late_answer_is_read_as_another",
        "pull request #636, which rewrites it",
    ),
    (
        "supervisor_handle/tests.rs",
        "a_turn_that_never_ran_does_not_hold_the_ones_after_it",
        "pull request #636, which rewrites it",
    ),
    (
        "supervisor_handle/tests.rs",
        "an_input_job_waits_for_the_supervisor_off_the_lock_after_the_sends_ahead_of_it",
        "pull request #636, which rewrites it",
    ),
    (
        "supervisor_handle/tests.rs",
        "the_tick_drops_a_broken_link_at_once_and_a_request_under_the_lock_fails_fast",
        "pull request #636, which rewrites it",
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

/// How many times `code`, with no white space, asks whether less than some milliseconds passed.
fn millisecond_bounds(code: &str) -> usize {
    code.split("elapsed()<")
        .skip(1)
        .filter(|bound| {
            let bound = bound.strip_prefix('=').unwrap_or(bound);
            let bound = bound.strip_prefix("std::").unwrap_or(bound);
            let bound = bound.strip_prefix("time::").unwrap_or(bound);
            bound.starts_with("Duration::from_millis(")
        })
        .count()
}

/// The function of each such comparison in `test_code`. Line breaks do not hide one, and a
/// comment does not make one.
fn clock_proofs(test_code: &str) -> Vec<&str> {
    let mut functions = vec![("", String::new())];
    let lines = test_code.lines().map(str::trim_start);
    for line in lines.filter(|line| !line.starts_with("//")) {
        if let Some(name) = function_name(line) {
            functions.push((name, String::new()));
        }
        if let Some((_, code)) = functions.last_mut() {
            code.extend(line.split_whitespace());
        }
    }
    functions
        .iter()
        .flat_map(|(name, code)| iter::repeat_n(*name, millisecond_bounds(code)))
        .collect()
}

#[test]
fn no_engine_test_shows_by_the_clock_that_a_call_did_not_wait() {
    let sources = engine_root().join("soyeht-engine").join("src");
    let mut files = Vec::new();
    rust_files(&sources, &mut files);
    let test_modules = test_modules(&files);
    let mut found = Vec::new();
    for file in &files {
        let source = fs::read_to_string(file).unwrap();
        let test_code = if is_test_module(file, &test_modules) {
            &source
        } else {
            &source[shipped(&source).len()..]
        };
        let relative = file.strip_prefix(&sources).unwrap().to_string_lossy();
        let relative = relative.replace('\\', "/");
        found.extend(
            clock_proofs(test_code)
                .into_iter()
                .map(|test| (relative.clone(), test.to_owned())),
        );
    }
    found.sort();
    let mut left: Vec<_> = LEFT
        .iter()
        .map(|(file, test, _)| ((*file).to_owned(), (*test).to_owned()))
        .collect();
    left.sort();
    assert_eq!(
        found, left,
        "a test of soyeht-engine asks the clock whether a call waited, or an entry of LEFT is no \
         longer there: hold the double at test_panes::Gate and let the call return while the gate \
         is closed, and remove the entry of a test that no longer asks"
    );
}

#[test]
fn the_clock_rule_recognises_a_comparison_however_it_is_written() {
    let code = "fn one_line() { assert!(t.elapsed() < Duration::from_millis(1)); }\n\
        async fn split<T>() {\n\
        assert!(t.elapsed()\n\
        <= std::time::Duration::from_millis(1));\n\
        }\n\
        // t.elapsed() < Duration::from_millis(1)\n\
        fn others() {\n\
        assert!(t.elapsed() >= Duration::from_millis(1));\n\
        assert!(t.elapsed() < Duration::from_secs(30));\n\
        }\n";
    assert_eq!(clock_proofs(code), ["one_line", "split"]);
}
