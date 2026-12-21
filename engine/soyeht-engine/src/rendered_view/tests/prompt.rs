//! The question a harness waits on: shown from its hook, answered only while it is the one held.

use super::*;
use soyeht_protocol::ErrorKind;

const CODEX: &str = "registry.codex-acp";

fn asked(harness: &str, tool: &str) -> Value {
    json!({"harness": harness, "event": "asked", "tool": tool, "summary": "touch ./probe-file"})
}

/// The hook of the pane's harness (Claude Code) tells it asks about `tool`.
fn ask_about(rig: &mut Rig, hook: &str, tool: &str) -> Value {
    rig.call_as(hook, "pane.view.ask", asked("registry.claude-acp", tool))
        .unwrap()
}

/// A pane whose harness asked about a command: the rig, the connection of the harness's hook, and
/// the id of the item that shows the question.
fn asking() -> (Rig, String, String) {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    ask_about(&mut rig, &hook, "Bash");
    let id = id_of(&last_item(&mut rig));
    (rig, hook, id)
}

fn settled(harness: &str) -> Value {
    json!({"harness": harness, "event": "settled"})
}

/// The last item of a whole read.
fn last_item(rig: &mut Rig) -> Value {
    let page = rig.read(None).unwrap();
    page["items"].as_array().unwrap().last().unwrap().clone()
}

fn id_of(item: &Value) -> String {
    item["localId"].as_str().unwrap().to_owned()
}

fn option_ids(item: &Value) -> Vec<String> {
    item["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| option["optionId"].as_str().unwrap().to_owned())
        .collect()
}

fn answer(rig: &mut Rig, item: &str, option: &str) -> Result<Value> {
    rig.call(
        "pane.view.answer",
        json!({"paneId": rig.pane, "itemId": item, "optionId": option, "idempotencyKey": "a-1"}),
    )
}

fn kind_of(result: Result<Value>) -> ErrorKind {
    errors::kind(&result.unwrap_err())
}

#[test]
fn a_question_the_harness_asks_is_shown_with_the_answers_of_its_dialog() {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    let told = ask_about(&mut rig, &hook, "Bash");
    assert_eq!(told["shown"], true);
    // The clients are told the view changed, and read the item.
    assert_eq!(rig.changes().len(), 1);
    let item = last_item(&mut rig);
    assert_eq!(item["kind"], "permission_request");
    assert_eq!(item["tool"]["status"], "pending");
    assert_eq!(item["tool"]["title"], "touch ./probe-file");
    assert_eq!(item["tool"]["kind"], "Bash");
    assert_eq!(option_ids(&item), ["1", "\u{1b}"]);
    assert_eq!(item["options"][0]["kind"], "allow_once");
    assert_eq!(item["options"][1]["kind"], "reject_once");
}

#[test]
fn the_hook_of_codex_asks_for_the_keys_of_its_own_dialog() {
    let mut rig = Rig::new(false);
    let hook = rig.pane_connection();
    rig.bind(&hook, CODEX, SESSION).unwrap();
    assert_eq!(rig.read(None).unwrap()["state"], "pending");
    rig.call_as(&hook, "pane.view.ask", asked(CODEX, "Bash"))
        .unwrap();
    let item = last_item(&mut rig);
    assert_eq!(option_ids(&item), ["y", "\u{1b}"]);
}

#[test]
fn a_question_about_a_tool_whose_dialog_is_not_known_is_shown_with_no_answers() {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    for tool in ["ExitPlanMode", "AskUserQuestion", "mcp__server__tool", ""] {
        ask_about(&mut rig, &hook, tool);
        let item = last_item(&mut rig);
        assert_eq!(item["kind"], "permission_request", "{tool}");
        assert_eq!(item["options"], json!([]), "{tool}");
        let id = id_of(&item);
        // The keys of another dialog are never typed into it: whatever is sent is refused.
        assert_eq!(
            kind_of(answer(&mut rig, &id, "1")),
            ErrorKind::InvalidParams,
            "{tool}"
        );
    }
}

#[test]
fn only_the_process_of_the_pane_asks_and_only_a_known_harness() {
    let mut rig = Rig::read_once();
    let own = rig.connection.clone();
    let refused = rig.call_as(&own, "pane.view.ask", asked("registry.claude-acp", "Bash"));
    assert_eq!(kind_of(refused), ErrorKind::ForbiddenRole);
    let hook = rig.pane_connection();
    let unknown = rig.call_as(&hook, "pane.view.ask", asked("registry.nothing", "Bash"));
    assert_eq!(kind_of(unknown), ErrorKind::InvalidParams);
    assert!(rig.core.rendered_views().prompts.is_empty());
}

#[test]
fn a_question_is_settled_by_the_hook_that_says_it_is_over() {
    let (mut rig, hook, id) = asking();
    rig.changes();
    let told = rig
        .call_as(&hook, "pane.view.ask", settled("registry.claude-acp"))
        .unwrap();
    assert_eq!(told["shown"], false);
    assert_eq!(rig.changes().len(), 1);
    let item = last_item(&mut rig);
    assert_eq!(item["localId"], id);
    assert_eq!(item["tool"]["status"], "completed");
    assert_eq!(item["options"], json!([]));
    // A late answer types nothing.
    assert_eq!(
        kind_of(answer(&mut rig, &id, "1")),
        ErrorKind::StaleReference
    );
}

#[test]
fn a_new_question_replaces_the_one_held() {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    ask_about(&mut rig, &hook, "Bash");
    let first = id_of(&last_item(&mut rig));
    rig.call_as(
        &hook,
        "pane.view.ask",
        asked("registry.claude-acp", "Write"),
    )
    .unwrap();
    let second = id_of(&last_item(&mut rig));
    assert_ne!(first, second);
    assert_eq!(
        kind_of(answer(&mut rig, &first, "1")),
        ErrorKind::StaleReference
    );
    // The first is settled in the view and the second is the one held.
    let page = rig.read(None).unwrap();
    let held: Vec<&Value> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "permission_request")
        .collect();
    assert_eq!(held.len(), 2);
    assert_eq!(held[0]["options"], json!([]));
    assert_eq!(option_ids(held[1]), ["1", "\u{1b}"]);
}

#[test]
fn an_answer_is_refused_unless_it_is_this_question_and_one_of_its_answers() {
    let (mut rig, hook, id) = asking();
    assert_eq!(
        kind_of(answer(&mut rig, "ask-0", "1")),
        ErrorKind::StaleReference
    );
    // Not a key of the dialog: never typed.
    for option in ["2", "rm -rf ~\r", "y"] {
        assert_eq!(
            kind_of(answer(&mut rig, &id, option)),
            ErrorKind::InvalidParams,
            "{option}"
        );
    }
    // The hook's own connection may not answer: it speaks for the pane's process.
    let refused = rig.call_as(
        &hook,
        "pane.view.answer",
        json!({"paneId": rig.pane, "itemId": id, "optionId": "1", "idempotencyKey": "a-2"}),
    );
    assert_eq!(kind_of(refused), ErrorKind::ForbiddenRole);
    assert!(rig.core.rendered_views().prompts.contains_key(&rig.pane));
}

#[test]
fn input_of_any_kind_into_the_pane_ends_the_question_but_a_focus_report_does_not() {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    ask_about(&mut rig, &hook, "Bash");
    let pane = rig.pane.clone();
    let typed = |bytes: &[u8]| STANDARD.encode(bytes);
    for focus in [&b"\x1b[I"[..], b"\x1b[O"] {
        input_sent(&mut rig.core, &pane, &typed(focus));
        assert!(rig.core.rendered_views().prompts.contains_key(&pane));
    }
    input_sent(&mut rig.core, &pane, &typed(b"n"));
    assert!(!rig.core.rendered_views().prompts.contains_key(&pane));
    let item = last_item(&mut rig);
    assert_eq!(item["tool"]["status"], "completed");
    assert_eq!(item["options"], json!([]));
}

#[test]
fn a_question_comes_back_when_the_view_is_made_again_and_ends_with_its_process_and_pane() {
    let mut rig = Rig::read_once();
    let hook = rig.pane_connection();
    ask_about(&mut rig, &hook, "Bash");
    // Nobody reads for a while: the engine lets the view go, and the next read has the question.
    rig.advance(RENDERED_VIEW_WATCH_SEC as i64 * 1000 + 1);
    advance(&mut rig.core).unwrap();
    assert!(!rig.core.rendered_views().entries[&rig.pane].view.holds());
    let item = last_item(&mut rig);
    assert_eq!(item["kind"], "permission_request");
    assert_eq!(option_ids(&item), ["1", "\u{1b}"]);

    // The pane's process is replaced: what its harness asked is gone with it.
    rig.core
        .panes
        .get_mut(&rig.pane)
        .unwrap()
        .stored
        .pane
        .generation += 1;
    advance(&mut rig.core).unwrap();
    assert!(rig.core.rendered_views().prompts.is_empty());

    let hook = rig.pane_connection();
    ask_about(&mut rig, &hook, "Bash");
    let pane = rig.pane.clone();
    rig.core.panes.get_mut(&pane).unwrap().stored.closed = true;
    rig.core.release_closed_pane(&pane).unwrap();
    assert!(rig.core.rendered_views().prompts.is_empty());
}
