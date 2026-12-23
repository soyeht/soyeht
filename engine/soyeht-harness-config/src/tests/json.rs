use serde_json::{Value, json};

use super::*;
use crate::{Format, Hook, Reason, remove_by_signature, show_change};

const EVENTS: [&str; 3] = ["SessionStart", "Stop", "PostToolUse"];
/// Files that hold no empty container of their own, so a removal with no record restores them.
const ROUND_TRIPS: [&str; 13] = [
    "braces",
    "no_hooks",
    "own_hooks",
    "tabs",
    "crlf",
    "no_newline",
    "bom",
    "indent4",
    "minified",
    "non_ascii",
    "deep",
    "empty",
    "blank",
];

/// A handler in the form with arguments and no shell, in a group.
fn handler() -> String {
    format!(
        r#"{{"hooks":[{{"type":"command","command":"{PROGRAM}","args":["--data-dir","/d","{MARKER}","x"],"timeout":5}}]}}"#
    )
}

fn hooks() -> Additions {
    let hook = |event: &str| Hook {
        event: event.to_owned(),
        value: handler(),
    };
    Additions::Json(EVENTS.iter().map(|event| hook(event)).collect())
}

fn parsed(bytes: &[u8]) -> Value {
    serde_json::from_slice(crate::text::without_mark(bytes)).unwrap()
}

#[test]
fn every_fixture_comes_back_byte_for_byte() {
    for name in ROUND_TRIPS {
        let file = fixture(&format!("json/{name}.json"));
        let insertion = there_and_back(&file, &hooks(), name);
        let value = parsed(&insertion.bytes);
        for event in EVENTS {
            let ours = value["hooks"][event].as_array().unwrap().last().unwrap();
            assert_eq!(
                *ours,
                serde_json::from_str::<Value>(&handler()).unwrap(),
                "{name}"
            );
        }
        // With the record lost, the signature finds them all.
        let removal = remove_by_signature(&insertion.bytes, Format::Json, &ours()).unwrap();
        let back = written(removal.outcome);
        if name == "empty" || name == "blank" {
            assert_eq!(parsed(back.as_bytes()), json!({}), "{name}");
        } else {
            assert_eq!(back.as_bytes(), file, "{name}");
        }
    }
}

#[test]
fn containers_that_were_empty_get_their_inside_back() {
    for name in ["minified_empty_hooks", "empty_containers", "inline_array"] {
        round_trip_interiors(&fixture(&format!("json/{name}.json")), name);
    }
    for text in [
        "{ \n\t }",
        "{\n  \"hooks\": {   },\n  \"a\": 1\n}",
        "{\"hooks\":{\"Stop\":[ ]}}",
    ] {
        round_trip_interiors(text.as_bytes(), text);
    }
}

fn round_trip_interiors(file: &[u8], name: &str) {
    let insertion = inserted(Some(file), &hooks());
    parsed(&insertion.bytes);
    let back = removed(&insertion.bytes, &insertion.record);
    assert_eq!(back, Outcome::Write(file.to_vec()), "{name}");
}

#[test]
fn a_file_it_creates_is_deleted_again_unless_something_was_added_to_it() {
    let insertion = inserted(None, &hooks());
    assert_eq!(
        removed(&insertion.bytes, &insertion.record),
        Outcome::Delete
    );
    let theirs = String::from_utf8(insertion.bytes.clone())
        .unwrap()
        .replacen("{\n", "{\n  \"model\": \"m\",\n", 1);
    let back = written(removed(theirs.as_bytes(), &insertion.record));
    assert_eq!(back, "{\n  \"model\": \"m\"\n}\n");
}

#[test]
fn the_new_text_follows_the_file() {
    let insertion = inserted(
        Some(&fixture("json/own_hooks.json")),
        &Additions::Json(vec![Hook {
            event: "Stop".to_owned(),
            value: r#"{"hooks":[{"type":"command","command":"c","args":[]}]}"#.to_owned(),
        }]),
    );
    let text = String::from_utf8(insertion.bytes.clone()).unwrap();
    let expected = r#"          { "type": "command", "command": "/usr/local/bin/notify-me done" }
        ]
      },
      {
        "hooks": [
          {
            "type": "command",
            "command": "c",
            "args": []
          }
        ]
      }
    ],
"#;
    assert!(text.contains(expected), "{text}");
    for (name, unit, end) in [("tabs", "\t", "\n"), ("crlf", "  ", "\r\n")] {
        let insertion = inserted(Some(&fixture(&format!("json/{name}.json"))), &hooks());
        let text = String::from_utf8(insertion.bytes).unwrap();
        assert!(
            text.contains(&format!("{end}{unit}{unit}\"SessionStart\": [")),
            "{text}"
        );
        assert_eq!(
            text.matches('\n').count(),
            text.matches(end).count(),
            "{name}"
        );
    }
    let minified = inserted(Some(&fixture("json/minified.json")), &hooks());
    assert!(!minified.bytes.contains(&b'\n'));
}

#[test]
fn the_change_is_shown_with_the_lines_around_it() {
    let insertion = inserted(
        Some(&fixture("json/own_hooks.json")),
        &Additions::Json(vec![Hook {
            event: "Stop".to_owned(),
            value: r#"{"command":"c"}"#.to_owned(),
        }]),
    );
    let expected = "...
            { \"type\": \"command\", \"command\": \"/usr/local/bin/notify-me done\" }
          ]
        },
+       {
+         \"command\": \"c\"
+       }
      ],
      \"PreToolUse\": [
        { \"matcher\": \"Bash\", \"hooks\": [{ \"type\": \"command\", \"command\": \"guard\" }] }
...
";
    assert_eq!(show_change(&insertion), expected);
    let created = show_change(&inserted(None, &hooks()));
    assert!(
        created.lines().all(|line| line.starts_with("+ ")),
        "{created}"
    );
}

#[test]
fn a_file_that_cannot_take_the_entries_is_refused_with_its_line() {
    let cases = [
        ("hooks_wrong_type", Reason::HooksShape, 3),
        ("event_wrong_type", Reason::HooksShape, 3),
        ("invalid", Reason::DoesNotParse, 3),
        ("comments", Reason::DoesNotParse, 2),
        ("trailing_comma", Reason::DoesNotParse, 3),
        ("duplicate_key", Reason::DuplicateKey, 4),
        ("root_array", Reason::RootNotObject, 1),
        ("too_deep", Reason::DoesNotParse, 2),
        ("two_documents", Reason::DoesNotParse, 2),
        ("not_utf8", Reason::NotUtf8, 2),
    ];
    for (name, reason, line) in cases {
        let file = fixture(&format!("json/{name}.json"));
        let refusal = insert(Some(&file), &hooks(), &ours()).unwrap_err();
        assert_eq!((refusal.reason, refusal.line), (reason, line), "{name}");
        assert!(refusal.to_string().starts_with(&format!("line {line}: ")));
        if name != "event_wrong_type" {
            let by_signature = remove_by_signature(&file, Format::Json, &ours());
            assert_eq!(
                by_signature.map_err(|refusal| refusal.reason),
                Err(reason),
                "{name}"
            );
        }
    }
    let bad = Additions::Json(vec![Hook {
        event: "Stop".to_owned(),
        value: "[1]".to_owned(),
    }]);
    let refusal = insert(None, &bad, &ours()).unwrap_err();
    assert_eq!(refusal.reason, Reason::BadEntry);
}

/// The inserted file of `own_hooks`, edited by the person.
fn edited(change: impl FnOnce(&mut String)) -> (Vec<u8>, Record) {
    let insertion = inserted(Some(&fixture("json/own_hooks.json")), &hooks());
    let mut text = String::from_utf8(insertion.bytes).unwrap();
    change(&mut text);
    (text.into_bytes(), insertion.record)
}

#[test]
fn an_entry_the_person_edited_stays_and_is_named() {
    let (file, record) = edited(|text| {
        let at = text.find("\"SessionStart\"").unwrap();
        let timeout = at + text[at..].find("\"timeout\": 5").unwrap();
        text.replace_range(timeout..timeout + 12, "\"timeout\": 9");
    });
    assert_eq!(state(&file, &record), Ok(State::Changed));
    let removal = remove(&file, &record).unwrap();
    let line = 1 + String::from_utf8_lossy(&file)
        .lines()
        .position(|line| line.contains("\"SessionStart\""))
        .unwrap();
    assert_eq!(
        removal.kept,
        [crate::Kept {
            at: "hooks.SessionStart".to_owned(),
            line: line + 1
        }]
    );
    let value = parsed(written(removal.outcome).as_bytes());
    assert_eq!(value["hooks"]["SessionStart"][0]["hooks"][0]["timeout"], 9);
    assert_eq!(value["hooks"]["Stop"].as_array().unwrap().len(), 1);
    assert_eq!(value["hooks"].get("PostToolUse"), None);
}

#[test]
fn an_entry_the_person_removed_is_missing_and_the_rest_still_goes() {
    let (file, record) = edited(|text| {
        let from = text.find(",\n    \"SessionStart\"").unwrap();
        let to = text.find(",\n    \"PostToolUse\"").unwrap();
        text.replace_range(from..to, "");
    });
    assert_eq!(state(&file, &record), Ok(State::Missing));
    let back = written(removed(&file, &record));
    assert_eq!(back.as_bytes(), fixture("json/own_hooks.json"));
}

#[test]
fn reordered_and_surrounded_entries_leave_the_persons_own() {
    let insertion = inserted(Some(&fixture("json/own_hooks.json")), &hooks());
    let mut value = parsed(&insertion.bytes);
    let stop = value["hooks"]["Stop"].as_array_mut().unwrap();
    stop.reverse();
    stop.push(json!({"command": "later"}));
    value["hooks"]["SessionStart"]
        .as_array_mut()
        .unwrap()
        .push(json!({"command": "later"}));
    let rewritten = serde_json::to_string_pretty(&value).unwrap().into_bytes();
    assert_eq!(state(&rewritten, &insertion.record), Ok(State::Intact));
    let after = parsed(written(removed(&rewritten, &insertion.record)).as_bytes());
    assert_eq!(
        after["hooks"]["Stop"][0]["hooks"][0]["command"],
        "/usr/local/bin/notify-me done"
    );
    assert_eq!(after["hooks"]["Stop"][1], json!({"command": "later"}));
    assert_eq!(
        after["hooks"]["SessionStart"],
        json!([{"command": "later"}])
    );
    assert_eq!(after["hooks"].get("PostToolUse"), None);
}

#[test]
fn the_signature_takes_only_our_handlers() {
    let shell = format!("test -x '{PROGRAM}' && '{PROGRAM}' {MARKER} x");
    let file = serde_json::to_string_pretty(&json!({
        "hooks": {
            "Stop": [
                {"matcher": "", "hooks": [
                    {"command": "mine"},
                    {"command": PROGRAM, "args": [MARKER]},
                    {"command": format!("{PROGRAM}-other {MARKER}")},
                    {"command": format!("{PROGRAM} status")},
                    {"command": "/elsewhere/soyeht", "args": [MARKER]},
                ]},
                {"commandWindows": shell},
            ],
            "Other": [{"command": shell}],
            "Odd": "not an array",
        }
    }))
    .unwrap();
    let removal = remove_by_signature(file.as_bytes(), Format::Json, &ours()).unwrap();
    let after = parsed(written(removal.outcome).as_bytes());
    let commands: Vec<&str> = after["hooks"]["Stop"][0]["hooks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["command"].as_str().unwrap())
        .collect();
    let other = format!("{PROGRAM}-other {MARKER}");
    let status = format!("{PROGRAM} status");
    assert_eq!(commands, ["mine", &other, &status, "/elsewhere/soyeht"]);
    assert_eq!(after["hooks"]["Stop"].as_array().unwrap().len(), 1);
    assert_eq!(after["hooks"].get("Other"), None);
    assert_eq!(after["hooks"]["Odd"], "not an array");
}

#[test]
fn a_file_of_a_megabyte_keeps_every_other_byte() {
    let rows: Vec<String> = (0..22_000)
        .map(|at| format!("    \"key{at:05}\": \"a value of some length here\""))
        .collect();
    let file = format!("{{\n  \"env\": {{\n{}\n  }}\n}}\n", rows.join(",\n"));
    assert!(file.len() > 1_000_000);
    round_trip(file.as_bytes(), &hooks(), "a megabyte");
}

#[test]
fn generated_files_round_trip() {
    let shapes = [
        "{\n  \"a\": 1\n}",
        "{\n  \"hooks\": {\n    \"Stop\": [\n      {\n        \"command\": \"x\"\n      }\n    ]\n  }\n}",
        "{\n  \"hooks\": {\n    \"Other\": []\n  },\n  \"z\": [\n    {}\n  ]\n}",
        "{\"a\": [1, 2], \"hooks\": {\"PostToolUse\": [{\"command\": \"x\"}]}}",
        "{\n  \"a\": {\n    \"b\": {\n      \"c\": null\n    }\n  },\n  \"hooks\": {\n    \"Stop\": [{}, {}]\n  }\n}",
    ];
    for file in variants(&shapes) {
        round_trip(&file, &hooks(), &String::from_utf8_lossy(&file));
    }
}
