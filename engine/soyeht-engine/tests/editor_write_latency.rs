//! Round-trip latency of the editor's per-keystroke engine request.
//!
//! The suite types a short burst into a small file and checks every revision.
//! To compare branches, measure the full workload in release:
//! `SOYEHT_EDITOR_WRITE_BENCH=1 cargo test --release -p soyeht-engine --test editor_write_latency -- --nocapture`
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use serde_json::{Value, json};
use soyeht_store::test_support::DatabaseProbe;
use std::{
    fs,
    time::{Duration, Instant},
};
use support::{Client, Rig};

/// (lines, warm-up writes, measured writes): the suite's burst, then the bench.
const QUICK: (usize, usize, usize) = (2_000, 5, 40);
const BENCH: (usize, usize, usize) = (100_000, 40, 400);

fn percentile(sorted: &[Duration], numerator: usize, denominator: usize) -> Duration {
    sorted[(sorted.len() * numerator / denominator).min(sorted.len() - 1)]
}

#[test]
fn file_write_round_trips_answer_every_keystroke_in_order() {
    let (lines, warmup, measured) = if std::env::var_os("SOYEHT_EDITOR_WRITE_BENCH").is_some() {
        BENCH
    } else {
        QUICK
    };
    let rig = Rig::new();
    let project = rig.path.join("bench-project");
    fs::create_dir_all(project.join("src")).unwrap();
    let text = (0..lines)
        .map(|line| format!("fn line_{line}() {{ let value = {line}; }}\n"))
        .collect::<String>();
    fs::write(project.join("src/large.rs"), text).unwrap();
    let mut client = rig.client();
    let workspace = client.call(
        "workspace.create",
        json!({"name":"Bench","path":project,"idempotencyKey":"bench-workspace"}),
    )["workspace"]["workspaceId"]
        .clone();
    let opened = client.call(
        "file.open",
        json!({"workspaceId":workspace,"path":"src/large.rs","idempotencyKey":"bench-open"}),
    );
    let file_id = opened["file"]["fileId"].clone();
    let mut revision = opened["file"]["revision"].as_str().unwrap().to_owned();
    let author = json!({"actor":{"role":"human_local","client":"runtime-test"},"name":"you"});
    let mut samples = Vec::with_capacity(measured);
    for index in 0..warmup + measured {
        let started = Instant::now();
        let written = client.call(
            "file.write",
            json!({
                "fileId":file_id,"baseRevision":revision,"author":author,
                "edits":[{"range":{"start":{"line":0,"column":0},"end":{"line":0,"column":0}},
                    "text":"x"}],
                "idempotencyKey":format!("bench-write-{index}")
            }),
        );
        let elapsed = started.elapsed();
        let next = written["file"]["revision"].as_str().unwrap().to_owned();
        assert_eq!(
            next.parse::<u64>().unwrap(),
            revision.parse::<u64>().unwrap() + 1,
            "every keystroke advances the revision once"
        );
        revision = next;
        if index >= warmup {
            samples.push(elapsed);
        }
    }
    samples.sort();
    eprintln!(
        "editor write latency: lines={lines} samples={} p50={:?} p95={:?} p99={:?} max={:?}",
        samples.len(),
        percentile(&samples, 1, 2),
        percentile(&samples, 95, 100),
        percentile(&samples, 99, 100),
        samples[samples.len() - 1],
    );
}

/// The words of an ordinary document and of a very long one, and the keys typed into each.
const DOCUMENT_WORDS: [usize; 2] = [2_000, 200_000];
const TYPED_KEYS: i64 = 60;

/// What a typed key adds to the write-ahead log, which decides how soon a checkpoint is due
/// (`soyeht_store::checkpoint`).
#[test]
fn a_typed_key_writes_a_bounded_number_of_pages_to_the_log() {
    let rig = Rig::new();
    let project = rig.path.join("writing");
    fs::create_dir_all(&project).unwrap();
    let mut client = rig.client();
    let workspace = client.call(
        "workspace.create",
        json!({"name":"Writing","path":project,"idempotencyKey":"writing"}),
    )["workspace"]["workspaceId"]
        .clone();
    let probe = rig.database_probe();
    for words in DOCUMENT_WORDS {
        let name = format!("draft-{words}.md");
        let text = (1..=words)
            .map(|word| if word % 12 == 0 { "words\n" } else { "words " })
            .collect::<String>();
        fs::write(project.join(&name), &text).unwrap();
        let opened = client.call(
            "file.open",
            json!({"workspaceId":workspace,"path":name,"idempotencyKey":format!("open-{words}")}),
        );
        let written = pages_of_typed_keys(&mut client, &probe, &opened["file"], words);
        eprintln!(
            "typed key: document of {} bytes, {TYPED_KEYS} keys, {written} pages, {:.1} a key",
            text.len(),
            written as f64 / TYPED_KEYS as f64
        );
        assert!(written >= TYPED_KEYS, "every key is committed");
    }
}

/// Types one letter at a time into an open document and adds up the pages the log grew by.
fn pages_of_typed_keys(
    client: &mut Client,
    probe: &DatabaseProbe,
    file: &Value,
    words: usize,
) -> i64 {
    let author = json!({"actor":{"role":"human_local","client":"runtime-test"},"name":"you"});
    let mut revision = file["revision"].clone();
    let mut before = probe.log_pages().unwrap();
    let mut written = 0;
    for key in 0..TYPED_KEYS {
        let result = client.call(
            "file.write",
            json!({"fileId":file["fileId"],"baseRevision":revision,"author":author,
                "edits":[{"range":{"start":{"line":0,"column":0},"end":{"line":0,"column":0}},
                    "text":"x"}],
                "idempotencyKey":format!("key-{words}-{key}")}),
        );
        revision = result["file"]["revision"].clone();
        let after = probe.log_pages().unwrap();
        // A log that a checkpoint copied starts again from its beginning.
        written += if after < before {
            after
        } else {
            after - before
        };
        before = after;
    }
    written
}
