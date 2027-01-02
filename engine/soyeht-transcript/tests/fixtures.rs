//! Every harness listed in `HARNESSES` has fixtures, and its decoder gives what they say.
//!
//! A fixture is `tests/fixtures/<slug>/<name>.jsonl` (synthetic lines, no real conversation) and
//! `<name>.expected.json`: `{"ignored": N, "items": [...]}`, the items of the whole page with
//! their `seq`. Run with `UPDATE_FIXTURES=1` to write the expected files, and read the diff.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use soyeht_protocol::{ToolStatus, limits::RENDERED_VIEW_WINDOW_ITEMS};
use soyeht_transcript::{Decoder, Draft, HARNESSES, Tail, View};
use std::{fs, path::PathBuf};

fn fixtures_of(slug: &str) -> Vec<PathBuf> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(slug);
    let mut found: Vec<PathBuf> = fs::read_dir(&folder)
        .unwrap_or_else(|_| panic!("harness `{slug}` has no fixtures folder"))
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "jsonl")
        })
        .collect();
    found.sort();
    found
}

#[test]
fn every_harness_decoder_gives_what_its_fixtures_say() {
    for harness in HARNESSES {
        let fixtures = fixtures_of(harness.slug);
        assert!(
            !fixtures.is_empty(),
            "harness `{}` has no fixture",
            harness.slug
        );
        for record in fixtures {
            let mut tail = Tail::new(record.clone(), harness.decoder);
            let mut view = View::default();
            let step = tail.poll().unwrap();
            assert!(!step.more && !step.reset && !step.earlier);
            view.apply(step.drafts, step.ignored, step.reset, step.earlier);
            let page = view.page(None, None);
            let got = json!({"ignored": page.ignored, "items": page.items});
            let expected_path = record.with_extension("expected.json");
            if std::env::var_os("UPDATE_FIXTURES").is_some() {
                fs::write(
                    &expected_path,
                    serde_json::to_string_pretty(&got).unwrap() + "\n",
                )
                .unwrap();
            }
            let expected: Value = serde_json::from_slice(
                &fs::read(&expected_path)
                    .unwrap_or_else(|_| panic!("{} has no expected file", record.display())),
            )
            .unwrap();
            assert_eq!(got, expected, "{}", record.display());
        }
    }
}

#[test]
fn every_harness_is_found_by_its_session_name_only() {
    for harness in HARNESSES {
        let home = std::env::temp_dir().join(format!(
            "soyeht-transcript-home-{}-{}",
            std::process::id(),
            harness.slug
        ));
        // Not there at all, and a name that would leave the folder: no record, no error.
        assert!(
            (harness.locate)(&home, "11111111-2222-3333-4444-555555555555")
                .unwrap()
                .is_none()
        );
        assert!(
            (harness.locate)(&home, "../../etc/passwd")
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn a_harness_answers_only_the_tools_of_the_dialog_it_was_seen_to_show() {
    for (id, shell) in [
        ("registry.gemini", 2),
        ("registry.cursor", 0),
        ("registry.antigravity-acp", 0),
    ] {
        let harness = soyeht_transcript::harness(id).unwrap();
        assert!(harness.answers("Bash").is_empty(), "{id}");
        assert_eq!(harness.answers("run_shell_command").len(), shell, "{id}");
    }
}

#[test]
fn a_user_message_without_text_gives_no_empty_bubble() {
    let cases = [
        (
            "registry.codex-acp",
            json!({"type": "response_item", "payload": {
                "type": "message", "role": "user",
                "content": [{"type": "input_image", "image_url": "data:image/png;base64,AA=="}]
            }}),
        ),
        (
            "registry.claude-acp",
            json!({"type": "user", "uuid": "u1", "message": {"role": "user", "content": ""}}),
        ),
        (
            "registry.claude-acp",
            json!({"type": "user", "uuid": "u2", "message": {
                "role": "user",
                "content": [{"type": "image", "source": {}}, {"type": "text", "text": "  "}]
            }}),
        ),
    ];
    for (id, record) in cases {
        let mut decoder = decoder(id);
        let mut drafts = Vec::new();
        assert!(decoder.record(0, &record, &mut drafts), "{id}");
        assert!(drafts.is_empty(), "{id}");
    }
}

fn decoder(id: &str) -> Box<dyn Decoder> {
    (soyeht_transcript::harness(id).unwrap().decoder)()
}

#[test]
fn open_step_keeps_its_call_past_the_answered_limit() {
    let mut dec = decoder("registry.antigravity-acp");
    let mut drafts = Vec::new();
    let call = |step: u64| {
        json!({"step_index": step, "source": "MODEL", "type": "PLANNER_RESPONSE",
            "tool_calls": [{"name": "run", "args": {}}]})
    };
    let ans = |step: u64, status: &str| {
        json!({
            "step_index": step,
            "source": "MODEL",
            "type": "RUN_COMMAND",
            "status": status
        })
    };
    assert!(dec.record(0, &call(1), &mut drafts));
    assert!(dec.record(0, &ans(2, "RUNNING"), &mut drafts));
    for i in 0..505u64 {
        let base = 10 + i * 2;
        assert!(dec.record(0, &call(base), &mut drafts));
        assert!(dec.record(0, &ans(base + 1, "DONE"), &mut drafts));
    }
    drafts.clear();
    assert!(dec.record(0, &ans(2, "DONE"), &mut drafts));
    assert_eq!(
        drafts,
        vec![Draft::ToolResult {
            call_id: "s1c0".into(),
            failed: false,
        }]
    );
}

/// Shows what `records` hold in `view` and gives its last number.
fn read_records(decoder: &mut dyn Decoder, view: &mut View, records: &[Value]) -> u64 {
    let mut drafts = Vec::new();
    for record in records {
        assert!(decoder.record(0, record, &mut drafts));
    }
    view.apply(drafts, 0, false, false);
    view.last_seq()
}

/// The ids of the items decoded when the harness writes its whole list again, which starts nothing
/// again for a client that has the view up to `seq`.
fn list_written_again(
    decoder: &mut dyn Decoder,
    view: &mut View,
    seq: u64,
    list: &[Value],
) -> Vec<String> {
    let mut next = Vec::new();
    assert!(decoder.record(0, &json!({"$set": {"messages": list}}), &mut next));
    let ids = next.iter().filter_map(Draft::item_id);
    let ids = ids.map(str::to_owned).collect();
    view.apply(next, 0, false, false);
    assert!(!view.page(Some(seq), None).reset);
    ids
}

fn drawn(view: &View) -> Vec<String> {
    let items = view.page(None, None).items.into_iter();
    items.map(|item| item.local_id).collect()
}

#[test]
fn full_message_list_past_the_window_decodes_only_changes_without_reset() {
    let mut dec = decoder("registry.gemini");
    let mut view = View::default();
    let msg =
        |i: usize, text: &str| json!({"id": format!("m{i}"), "type": "user", "content": text});
    let mut list: Vec<Value> = (0..RENDERED_VIEW_WINDOW_ITEMS + 5)
        .map(|i| msg(i, "hi"))
        .collect();
    let seq = read_records(dec.as_mut(), &mut view, &list);

    let mut same = Vec::new();
    assert!(dec.record(0, &json!({"$set": {"messages": list}}), &mut same));
    assert!(same.is_empty());

    let last = list.len() - 1;
    list[last] = msg(last, "edited");
    list.push(msg(last + 1, "new"));
    let ids = list_written_again(dec.as_mut(), &mut view, seq, &list);
    assert_eq!(ids, [format!("m{last}"), format!("m{}", last + 1)]);
}

fn gemini_tool_message(i: usize) -> Value {
    json!({
        "id": format!("m{i}"),
        "type": "gemini",
        "content": "step",
        "toolCalls": [{"id": format!("c{i}"), "name": "run",
            "args": {"command": "ls"}, "status": "success"}]
    })
}

#[test]
fn full_message_list_with_tool_calls_past_window_does_not_reset() {
    let mut dec = decoder("registry.gemini");
    let mut view = View::default();
    let count = RENDERED_VIEW_WINDOW_ITEMS / 2 + 10;
    let mut list: Vec<Value> = (0..count).map(gemini_tool_message).collect();
    let seq = read_records(dec.as_mut(), &mut view, &list);

    list.push(json!({"id": "m_new", "type": "user", "content": "next"}));
    assert_eq!(
        list_written_again(dec.as_mut(), &mut view, seq, &list),
        ["m_new"]
    );

    // A reader that began in the middle of the file takes the older messages the list gives it.
    let mut late = decoder("registry.gemini");
    let mut short = View::default();
    read_records(late.as_mut(), &mut short, &list[count - 2..]);
    let set = json!({"$set": {"messages": list}});
    read_records(late.as_mut(), &mut short, std::slice::from_ref(&set));
    let oldest = count + 1 - RENDERED_VIEW_WINDOW_ITEMS / 2;
    assert_eq!(
        short.page(None, None).items[0].local_id,
        format!("m{oldest}")
    );
    // Told again, the list changes nothing.
    let mut again = Vec::new();
    assert!(late.record(0, &set, &mut again));
    assert!(again.is_empty());
}

#[test]
fn set_messages_editing_an_earlier_message_truncates_and_keeps_order() {
    let m1 = json!({"id": "m1", "type": "user", "content": "one"});
    let m2 = |call: &str| {
        json!({"id": "m2", "type": "gemini", "content": "two", "toolCalls": [
            {"id": call, "name": "run", "args": {"command": "ls"}, "status": "success"}
        ]})
    };
    let m3 = json!({"id": "m3", "type": "user", "content": "three"});
    // The changed one is before the last that was read, and the last itself.
    for read in [
        vec![m1.clone(), m2("c1"), m3.clone()],
        vec![m1.clone(), m2("c1")],
    ] {
        let mut dec = decoder("registry.gemini");
        let mut view = View::default();
        let seq = read_records(dec.as_mut(), &mut view, &read);

        let mut update = Vec::new();
        let record = json!({"$set": {"messages": [m1, m2("c2"), m3]}});
        assert!(dec.record(0, &record, &mut update));
        view.apply(update, 0, false, false);
        assert!(view.page(Some(seq), None).reset);
        let page = view.page(None, None);
        let ids: Vec<_> = page.items.iter().map(|i| i.local_id.as_str()).collect();
        assert_eq!(ids, ["m1", "m2", "c2", "m3"]);
    }
}

#[test]
fn set_messages_rewind_into_evicted_tool_history_keeps_remaining_messages() {
    let mut dec = decoder("registry.gemini");
    let mut view = View::default();
    let count = RENDERED_VIEW_WINDOW_ITEMS / 2 + 10;
    let history: Vec<Value> = (0..count).map(gemini_tool_message).collect();
    read_records(dec.as_mut(), &mut view, &history);

    let mut rewound = history[..2].to_vec();
    rewound.push(json!({"id": "m2_new", "type": "user", "content": "rewound"}));
    let mut update = Vec::new();
    assert!(dec.record(0, &json!({"$set": {"messages": rewound}}), &mut update));
    view.apply(update, 0, false, false);
    assert_eq!(drawn(&view), ["m0", "c0", "m1", "c1", "m2_new"]);
}

#[test]
fn turn_ends_without_turn_id_use_their_file_offset() {
    let mut dec = decoder("registry.codex-acp");
    let mut drafts = Vec::new();
    let user = json!({"type": "response_item", "payload": {
        "type": "message", "role": "user",
        "content": [{"type": "input_text", "text": "hi"}]
    }});
    let done = json!({"type": "event_msg", "payload": {"type": "task_complete"}});
    assert!(dec.record(0, &user, &mut drafts));
    assert!(dec.record(100, &done, &mut drafts));
    assert!(dec.record(200, &user, &mut drafts));
    assert!(dec.record(300, &done, &mut drafts));
    let mut view = View::default();
    view.apply(drafts, 0, false, false);
    assert_eq!(drawn(&view), ["o0", "o100#end", "o200", "o300#end"]);
}

#[test]
fn user_message_settles_open_calls_as_failed_and_bounds_open_list() {
    let mut dec = decoder("registry.cursor");
    let tool = json!({"role": "assistant", "message": {"content": [
        {"type": "tool_use", "name": "run", "input": {"command": "ls"}}
    ]}});
    let user = json!({"role": "user", "message": {"content": [
        {"type": "text", "text": "<user_query>next</user_query>"}
    ]}});
    let mut drafts = Vec::new();
    assert!(dec.record(0, &tool, &mut drafts));
    assert!(dec.record(100, &user, &mut drafts));
    let mut view = View::default();
    view.apply(drafts, 0, false, false);
    let items = view.page(None, None).items;
    assert_eq!(
        items[0].tool.as_ref().map(|t| t.status.clone()),
        Some(ToolStatus::Failed)
    );

    let mut flooded = Vec::new();
    for i in 0..(RENDERED_VIEW_WINDOW_ITEMS + 10) as u64 {
        assert!(dec.record(200 + i, &tool, &mut flooded));
    }
    flooded.clear();
    assert!(dec.record(10_000, &user, &mut flooded));
    let settled = flooded
        .iter()
        .filter(|d| matches!(d, Draft::ToolResult { failed: true, .. }))
        .count();
    assert_eq!(settled, RENDERED_VIEW_WINDOW_ITEMS);
}

#[test]
fn a_call_never_answered_does_not_take_the_answer_of_the_next_turn() {
    let mut dec = decoder("registry.antigravity-acp");
    let mut view = View::default();
    read_records(
        dec.as_mut(),
        &mut view,
        &[
            json!({"step_index": 10, "source": "MODEL", "type": "PLANNER_RESPONSE",
                "tool_calls": [{"name": "run", "args": {}}, {"name": "run", "args": {}}]}),
            json!({"step_index": 11, "source": "MODEL", "type": "RUN_COMMAND", "status": "DONE"}),
            json!({"step_index": 12, "source": "USER", "type": "USER_INPUT", "content": "next"}),
            json!({"step_index": 13, "source": "MODEL", "type": "PLANNER_RESPONSE",
                "tool_calls": [{"name": "run", "args": {}}]}),
            json!({"step_index": 14, "source": "MODEL", "type": "RUN_COMMAND", "status": "DONE"}),
            json!({"step_index": 15, "source": "MODEL", "type": "PLANNER_RESPONSE",
                "tool_calls": [{"name": "run", "args": {}}]}),
            json!({"step_index": 16, "source": "MODEL", "type": "PLANNER_RESPONSE",
                "content": "done"}),
        ],
    );
    let items = view.page(None, None).items.into_iter();
    let statuses: Vec<_> = items
        .filter_map(|item| Some((item.local_id, item.tool?.status)))
        .collect();
    let expected = [
        ("s10c0", ToolStatus::Completed),
        ("s10c1", ToolStatus::Failed),
        ("s13c0", ToolStatus::Completed),
        ("s15c0", ToolStatus::Failed),
    ];
    assert_eq!(
        statuses,
        expected.map(|(id, status)| (id.to_owned(), status))
    );
}
