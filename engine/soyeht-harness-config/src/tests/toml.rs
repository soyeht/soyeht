use super::*;
use crate::{Format, Kept, Reason, remove_by_signature, show_change};

/// Files that are accepted and come back byte for byte.
const ROUND_TRIPS: [&str; 13] = [
    "comment_only",
    "settings",
    "tabs",
    "crlf",
    "no_newline",
    "bom",
    "blank_tail",
    "comment_tail",
    "non_ascii",
    "deep",
    "servers_header",
    "empty",
    "blank",
];

fn server() -> String {
    format!(
        "[mcp_servers.soyeht]\ncommand = \"{SERVER}\"\nargs = [\"--data-dir\", \"/d\"]\nenv_vars = [\"BINDING\"]\n"
    )
}

fn hook(event: &str) -> String {
    format!(
        "[[hooks.{event}]]\n\n[[hooks.{event}.hooks]]\ntype = \"command\"\ncommand = \"'{PROGRAM}' {MARKER} x\"\ntimeout = 5\n"
    )
}

fn entries() -> Additions {
    Additions::Toml(vec![server(), hook("SessionStart"), hook("Stop")])
}

#[test]
fn every_fixture_comes_back_byte_for_byte() {
    for name in ROUND_TRIPS {
        let file = fixture(&format!("toml/{name}.toml"));
        let insertion = there_and_back(&file, &entries(), name);
        // With the record lost, the signature finds them all. What it leaves means the same, and
        // only the blank lines and the last newline can differ.
        let removal = remove_by_signature(&insertion.bytes, Format::Toml, &ours()).unwrap();
        assert_eq!(removal.kept, [], "{name}");
        let after = written(removal.outcome);
        let before = String::from_utf8(file).unwrap();
        let lines = |text: &str| {
            let lines = text.lines().filter(|line| !line.trim().is_empty());
            lines.map(str::to_owned).collect::<Vec<_>>()
        };
        assert_eq!(lines(&after), lines(&before), "{name}");
    }
}

#[test]
fn a_file_it_creates_is_deleted_again_unless_something_was_added_to_it() {
    let insertion = inserted(None, &entries());
    assert_eq!(
        removed(&insertion.bytes, &insertion.record),
        Outcome::Delete
    );
    let text = String::from_utf8(insertion.bytes.clone()).unwrap();
    let theirs = format!("model = \"m\"\n\n{text}");
    let back = written(removed(theirs.as_bytes(), &insertion.record));
    assert_eq!(back, "model = \"m\"\n\n");
}

#[test]
fn the_change_is_shown_with_the_lines_around_it() {
    let insertion = inserted(
        Some(&fixture("toml/settings.toml")),
        &Additions::Toml(vec!["[mcp_servers.soyeht]\ncommand = \"c\"\n".to_owned()]),
    );
    let expected = "...
  \n  [profiles.quiet]
  model = \"other-model\"
+ \n+ [mcp_servers.soyeht]
+ command = \"c\"
";
    assert_eq!(show_change(&insertion), expected);
}

#[test]
fn a_file_that_cannot_take_the_entries_is_refused_with_its_line() {
    let cases = [
        ("hooks_wrong_type", Reason::HooksShape, 2),
        ("inline_event", Reason::HooksShape, 2),
        ("inline_servers", Reason::HooksShape, 2),
        ("name_taken", Reason::NameTaken, 1),
        ("invalid", Reason::DoesNotParse, 2),
        ("duplicate_key", Reason::DuplicateKey, 2),
        ("too_deep", Reason::DoesNotParse, 1),
    ];
    for (name, reason, line) in cases {
        let file = fixture(&format!("toml/{name}.toml"));
        let refusal = insert(Some(&file), &entries(), &ours()).unwrap_err();
        assert_eq!((refusal.reason, refusal.line), (reason, line), "{name}");
    }
    for bad in ["command = 1\n", "[a\n", ""] {
        let additions = Additions::Toml(vec![bad.to_owned()]);
        let refusal = insert(None, &additions, &ours()).unwrap_err();
        assert!(
            matches!(refusal.reason, Reason::BadEntry | Reason::DoesNotParse),
            "{bad:?}"
        );
    }
}

/// The inserted file of `settings`, edited by the person.
fn edited(change: impl FnOnce(&mut String)) -> (String, Record) {
    let insertion = inserted(Some(&fixture("toml/settings.toml")), &entries());
    let mut text = String::from_utf8(insertion.bytes).unwrap();
    change(&mut text);
    (text, insertion.record)
}

fn line_of(text: &str, part: &str) -> usize {
    1 + text.lines().position(|line| line.contains(part)).unwrap()
}

#[test]
fn an_entry_the_person_edited_stays_and_is_named() {
    // A key added under our header, a key after our last line, and a value of ours changed.
    let changes: [(&str, &str, &str, &str); 3] = [
        (
            "env_vars = [\"BINDING\"]\n",
            "env_vars = [\"BINDING\"]\nstartup_timeout_sec = 20\n",
            "mcp_servers.soyeht",
            "[mcp_servers.soyeht]",
        ),
        (
            "[[hooks.SessionStart]]\n",
            "[[hooks.SessionStart]]\nmatcher = \"startup\"\n",
            "hooks.SessionStart",
            "[[hooks.SessionStart]]",
        ),
        (
            "args = [\"--data-dir\", \"/d\"]",
            "args = []",
            "mcp_servers.soyeht",
            "[mcp_servers.soyeht]",
        ),
    ];
    for (from, to, at, header) in changes {
        let (file, record) = edited(|text| *text = text.replacen(from, to, 1));
        assert_eq!(state(file.as_bytes(), &record), Ok(State::Changed), "{to}");
        let removal = remove(file.as_bytes(), &record).unwrap();
        let line = line_of(&file, header);
        assert_eq!(
            removal.kept,
            [Kept {
                at: at.to_owned(),
                line
            }],
            "{to}"
        );
        let after = written(removal.outcome);
        assert!(after.contains(to), "{after}");
        assert!(
            !after.contains(
                "hooks.Stop]]\n\n[[hooks.Stop.hooks]]\ntype = \"command\"\ncommand = \"'"
            )
        );
    }
}

#[test]
fn a_key_added_after_our_last_block_keeps_that_block() {
    let (file, record) = edited(|text| text.push_str("statusMessage = \"mine\"\n"));
    assert_eq!(state(file.as_bytes(), &record), Ok(State::Changed));
    let removal = remove(file.as_bytes(), &record).unwrap();
    assert_eq!(removal.kept.len(), 1);
    let after = written(removal.outcome);
    assert!(
        after.ends_with("timeout = 5\nstatusMessage = \"mine\"\n"),
        "{after}"
    );
    assert!(!after.contains("soyeht-mcp"), "{after}");
}

#[test]
fn an_entry_the_person_removed_is_missing_and_the_rest_still_goes() {
    let (file, record) = edited(|text| *text = text.replace(&format!("\n{}", server()), ""));
    assert_eq!(state(file.as_bytes(), &record), Ok(State::Missing));
    let back = written(removed(file.as_bytes(), &record));
    assert_eq!(back.as_bytes(), fixture("toml/settings.toml"));
}

#[test]
fn entries_that_were_moved_or_rewritten_are_still_found() {
    let original = String::from_utf8(fixture("toml/settings.toml")).unwrap();
    // Ours between the person's tables, other spacing and a comment: as a program that writes the
    // file again might leave it.
    let (file, record) = edited(|text| {
        let ours = text
            .split_off(original.len())
            .replace("timeout = 5", "timeout=5");
        let at = text.find("[mcp_servers.files]").unwrap();
        text.insert_str(at, &format!("{}\n# mine\n", ours.trim_start()));
    });
    assert_eq!(state(file.as_bytes(), &record), Ok(State::Intact));
    let after = written(removed(file.as_bytes(), &record));
    let lines = |text: &str| {
        let lines = text
            .lines()
            .filter(|line| !line.trim().is_empty() && *line != "# mine");
        lines.map(str::to_owned).collect::<Vec<_>>()
    };
    assert_eq!(lines(&after), lines(&original), "{after}");
    assert!(after.contains("\n# mine\n[mcp_servers.files]"), "{after}");
}

#[test]
fn a_comment_that_ends_the_file_in_any_letters_stays() {
    // No final newline, and our table is found by its header, not by the text written.
    let insertion = inserted(None, &entries());
    let text = String::from_utf8(insertion.bytes).unwrap();
    let file = format!("{}# é ação ✓", text.replace("timeout = 5", "timeout=5"));
    let after = written(removed(file.as_bytes(), &insertion.record));
    assert!(after.ends_with("# é ação ✓"), "{after}");
    assert!(!after.contains("soyeht"), "{after}");
}

#[test]
fn the_signature_takes_only_our_tables_and_handlers() {
    let mine = format!(
        "[[hooks.Stop]]\n\n[[hooks.Stop.hooks]]\ncommand = \"mine\"\n\n[[hooks.Stop.hooks]]\ncommand = \"'{PROGRAM}' {MARKER}\"\n\n[mcp_servers.other]\ncommand = \"{SERVER}-old\"\n\n[mcp_servers.any_name]\ncommand = \"{SERVER}\"\n\n[mcp_servers.any_name.env]\nA = \"1\"\n"
    );
    let removal = remove_by_signature(mine.as_bytes(), Format::Toml, &ours()).unwrap();
    assert_eq!(removal.kept, []);
    let expected = format!(
        "[[hooks.Stop]]\n\n[[hooks.Stop.hooks]]\ncommand = \"mine\"\n\n[mcp_servers.other]\ncommand = \"{SERVER}-old\"\n"
    );
    assert_eq!(written(removal.outcome).trim_end(), expected.trim_end());
    let inline = format!("a = 1\nmcp_servers = {{ s = {{ command = \"{SERVER}\" }} }}\n");
    let removal = remove_by_signature(inline.as_bytes(), Format::Toml, &ours()).unwrap();
    assert_eq!(
        removal.kept,
        [Kept {
            at: "mcp_servers.s".to_owned(),
            line: 2
        }]
    );
    assert_eq!(written(removal.outcome), inline);
}

#[test]
fn a_file_of_a_megabyte_keeps_every_other_byte() {
    let rows: Vec<String> = (0..26_000)
        .map(|at| format!("key{at:05} = \"a value of some length here\""))
        .collect();
    let file = format!("[env]\n{}\n", rows.join("\n"));
    assert!(file.len() > 1_000_000);
    round_trip(file.as_bytes(), &entries(), "a megabyte");
}

#[test]
fn generated_files_round_trip() {
    let shapes = [
        "a = 1",
        "[t]\n  a = 1\n  b = [\n    1,\n  ]",
        "[[hooks.Stop]]\n\n[[hooks.Stop.hooks]]\ncommand = \"x\"",
        "[mcp_servers.other]\ncommand = \"y\" # c\n\n# last",
        "a = \"\"\"\n[not.a.header]\n\"\"\"\n\n[hooks.state]\n",
    ];
    for file in variants(&shapes) {
        round_trip(&file, &entries(), &String::from_utf8_lossy(&file));
    }
}
