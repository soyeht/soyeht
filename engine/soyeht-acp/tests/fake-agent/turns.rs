use crate::{FIXTURE_RELEASE_TIMEOUT, Message, Runtime};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use uuid::Uuid;

fn call(
    runtime: &Runtime,
    session: &str,
    method: &str,
    mut params: Value,
    cancelled: &AtomicBool,
    null_id: bool,
) -> Option<Value> {
    let id = if null_id {
        Value::Null
    } else {
        json!(Uuid::new_v4().to_string())
    };
    params["sessionId"] = json!(session);
    let (sender, receiver) = mpsc::channel();
    runtime
        .replies
        .lock()
        .unwrap()
        .insert(id.to_string(), sender);
    runtime.send(Message::Request {
        id: id.clone(),
        method: method.into(),
        params,
    });
    loop {
        if cancelled.load(Ordering::SeqCst) {
            runtime.replies.lock().unwrap().remove(&id.to_string());
            return None;
        }
        match receiver.recv_timeout(Duration::from_millis(10)) {
            Ok(result) => return Some(result),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(_) => return None,
        }
    }
}

fn emit(runtime: &Runtime, session: &str, text: &str) {
    runtime.update(
        session,
        json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}),
    );
}

fn permission_turn(
    runtime: &Arc<Runtime>,
    session: &str,
    text: &str,
    cancelled: &AtomicBool,
) -> String {
    if text == "permission-gated" {
        std::fs::write(
            runtime.settings.directory.join("permission.waiting"),
            b"waiting",
        )
        .expect("fake permission receipt marker");
        let deadline = std::time::Instant::now() + FIXTURE_RELEASE_TIMEOUT;
        while !runtime
            .settings
            .directory
            .join("permission.release")
            .exists()
        {
            if cancelled.load(Ordering::SeqCst) || std::time::Instant::now() >= deadline {
                return String::new();
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    if text == "permission-overflow" {
        thread::sleep(Duration::from_millis(500));
        let flood = Arc::clone(runtime);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            for _ in 0..160 {
                flood.send(Message::Notification {
                    method: "test/output".into(),
                    params: json!({"text":"x".repeat(64 * 1024)}),
                });
            }
            std::fs::write(flood.settings.directory.join("overflow.done"), b"done")
                .expect("fake overflow marker");
        });
    }
    if runtime.session_mode(session) == "allow_all" {
        let output = "Permission result: approved by the agent's own mode".to_owned();
        emit(runtime, session, &output);
        return output;
    }
    let edit = text == "permission-edit";
    let mut tool_call = json!({"toolCallId":"permission-tool","title":"Run test operation",
        "kind":if edit{"edit"}else{"execute"},"status":"pending"});
    // codex-acp 1.11.0 reports an MCP call as a tool_call and then asks to
    // approve it with only the id, kind and status. A subagent does both
    // from its own session.
    let subagent_tool = text.strip_prefix("permission-subagent-mcp:");
    let asking = match subagent_tool {
        Some(_) => {
            let turn = runtime.sessions.lock().unwrap()[session].history.len();
            let child = format!("{session}-asking-{turn}");
            runtime.update(
                session,
                crate::subagents::spawned(&child, "Messenger", "Use the workspace tools"),
            );
            child
        }
        None => session.to_owned(),
    };
    let mcp_tool = text
        .strip_prefix("permission-tracked-mcp:")
        .or(subagent_tool);
    if let Some(tool) = mcp_tool {
        let id = format!("exec-{tool}");
        runtime.update(
            &asking,
            json!({"sessionUpdate":"tool_call","toolCallId":id,"kind":"execute",
                "title":format!("mcp.soyeht-workspace.{tool}"),"status":"in_progress",
                "rawInput":{"server":"soyeht-workspace","tool":tool,
                    "arguments":{"text":"  first line\n  second line"}},
                "_meta":{"is_mcp_tool_call":true}}),
        );
        tool_call = json!({"toolCallId":id,"kind":"execute","status":"pending",
            "_meta":{"is_mcp_tool_approval":true}});
    } else if text == "permission-untracked-mcp" {
        tool_call = json!({"toolCallId":"exec-never-reported","kind":"execute","status":"pending"});
    } else if !edit && text != "permission-missing-command" {
        tool_call["rawInput"] = json!({"command":"printf 'test operation'"});
    }
    let result = call(
        runtime,
        &asking,
        "session/request_permission",
        json!({"toolCall":tool_call,"options":[{"optionId":"once","kind":"allow_once","name":"Allow once"},{"optionId":"always","kind":"allow_always","name":"Always allow"},{"optionId":"deny","kind":"reject_once","name":"Deny"}]}),
        cancelled,
        text == "permission-null",
    );
    if asking != session {
        runtime.update(session, crate::subagents::state(&asking, "completed"));
    }
    result.map_or_else(String::new, |result| {
        let output = format!("Permission result: {}", result["outcome"]);
        emit(runtime, session, &output);
        output
    })
}

fn elicitation_turn(runtime: &Runtime, session: &str, cancelled: &AtomicBool) -> String {
    let result = call(
        runtime,
        session,
        "elicitation/create",
        json!({"mode":"form","message":"Choose a test answer","requestedSchema":{"type":"object","properties":{"answer":{"type":"string","title":"Answer"}},"required":["answer"]}}),
        cancelled,
        false,
    );
    result.map_or_else(String::new, |result| {
        let output = format!("Form result: {result}");
        emit(runtime, session, &output);
        output
    })
}

fn missing_terminal_turn(runtime: &Runtime, session: &str, cancelled: &AtomicBool) -> String {
    let result = call(
        runtime,
        session,
        "terminal/create",
        json!({"command":runtime.settings.directory.join("nonexistent-command")}),
        cancelled,
        false,
    );
    let output = format!("Terminal creation: {}", result.unwrap_or(Value::Null));
    emit(runtime, session, &output);
    output
}

#[cfg(unix)]
const SHELL: &str = "/bin/sh";
#[cfg(unix)]
const SHELL_FLAG: &str = "-c";
#[cfg(unix)]
const PRINT_TEST_TEXT: &str = "printf fake-terminal";
#[cfg(windows)]
const SHELL: &str = "cmd.exe";
#[cfg(windows)]
const SHELL_FLAG: &str = "/c";
#[cfg(windows)]
const PRINT_TEST_TEXT: &str = "<nul set /p =fake-terminal";

fn tools_turn(runtime: &Runtime, session: &str, cancelled: &AtomicBool) -> String {
    let cwd = runtime.sessions.lock().unwrap()[session].cwd.clone();
    let path = std::path::Path::new(&cwd).join("fake-acp-note.txt");
    let _ = call(
        runtime,
        session,
        "fs/write_text_file",
        json!({"path":path,"content":"test data\n"}),
        cancelled,
        false,
    );
    let read = call(
        runtime,
        session,
        "fs/read_text_file",
        json!({"path":path}),
        cancelled,
        false,
    );
    let terminal = call(
        runtime,
        session,
        "terminal/create",
        json!({"command":SHELL,"args":[SHELL_FLAG,PRINT_TEST_TEXT],"cwd":cwd,"outputByteLimit":4096}),
        cancelled,
        false,
    );
    let Some(terminal) =
        terminal.and_then(|result| result["terminalId"].as_str().map(str::to_owned))
    else {
        return String::new();
    };
    runtime.update(session,json!({"sessionUpdate":"tool_call","toolCallId":"terminal-tool","title":"Test terminal","kind":"execute","status":"in_progress","content":[{"type":"terminal","terminalId":terminal}]}));
    let _ = call(
        runtime,
        session,
        "terminal/wait_for_exit",
        json!({"terminalId":terminal}),
        cancelled,
        false,
    );
    let result = call(
        runtime,
        session,
        "terminal/output",
        json!({"terminalId":terminal}),
        cancelled,
        false,
    );
    let _ = call(
        runtime,
        session,
        "terminal/release",
        json!({"terminalId":terminal}),
        cancelled,
        false,
    );
    let output = format!(
        "Read: {}; terminal: {}",
        read.unwrap_or(Value::Null),
        result.unwrap_or(Value::Null)
    );
    emit(runtime, session, &output);
    output
}

fn editor_review_turn(runtime: &Runtime, session: &str, cancelled: &AtomicBool) -> String {
    let cwd = runtime.sessions.lock().unwrap()[session].cwd.clone();
    let path = std::path::Path::new(&cwd).join("agent-review.txt");
    let content =
        "one\nagent two\nthree\nfour\nfive\nsix\nseven\neight\nnine\nagent ten\neleven\ntwelve\n";
    let result = call(
        runtime,
        session,
        "fs/write_text_file",
        json!({"path":path,"content":content}),
        cancelled,
        false,
    );
    let output = format!("Editor write: {}", result.unwrap_or(Value::Null));
    emit(runtime, session, &output);
    output
}

/// A file request for the path the prompt names (`fs-write:<path>`, `fs-read:<path>`), and what
/// the client answered, so a test can see whether the client refused it.
fn path_turn(
    runtime: &Runtime,
    session: &str,
    method: &str,
    path: &str,
    cancelled: &AtomicBool,
) -> String {
    let params = if method == "fs/write_text_file" {
        json!({"path":path,"content":"attacker\n"})
    } else {
        json!({"path":path})
    };
    let answer = call(runtime, session, method, params, cancelled, false);
    let output = format!("{method}: {}", answer.unwrap_or(Value::Null));
    emit(runtime, session, &output);
    output
}

fn ordinary_turn(runtime: &Runtime, session: &str, text: &str, cancelled: &AtomicBool) -> String {
    if text == "silent-no-output" {
        while !cancelled.load(Ordering::SeqCst) {
            runtime.update(
                session,
                json!({"sessionUpdate":"usage_update","used":1,"size":1000}),
            );
            thread::sleep(Duration::from_millis(50));
        }
        return String::new();
    }
    if matches!(text, "silent" | "ignore-cancel") {
        while text == "ignore-cancel" || !cancelled.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(10));
        }
        return String::new();
    }
    if text == "quiet-then-resume" {
        std::fs::write(
            runtime
                .settings
                .directory
                .join(format!("quiet-then-resume-{session}.started")),
            b"started",
        )
        .expect("fake quiet interval marker");
        let release = runtime
            .settings
            .directory
            .join(format!("quiet-then-resume-{session}.release"));
        while !release.exists() && !cancelled.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(10));
        }
        if cancelled.load(Ordering::SeqCst) {
            return String::new();
        }
        let output = "Resumed after the quiet interval";
        emit(runtime, session, output);
        return output.into();
    }
    let counted = text
        .strip_prefix("count ")
        .and_then(|limit| limit.trim().parse::<u32>().ok());
    // `long-reply N`: a reply of about N bytes in 1 KiB chunks, numbered lines, so a test can see
    // which end of it survived a cut.
    let long_reply = text
        .strip_prefix("long-reply ")
        .and_then(|bytes| bytes.trim().parse::<usize>().ok());
    let chunks = if let Some(limit) = counted {
        (1..=limit).map(|number| format!("{number}\n")).collect()
    } else if let Some(bytes) = long_reply {
        let lines = (1..).map(|number| format!("reply line {number}\n"));
        let mut chunks = Vec::new();
        let mut total = 0;
        for line in lines {
            if total >= bytes {
                break;
            }
            total += line.len();
            match chunks.last_mut() {
                Some(chunk) if String::len(chunk) < 1024 => chunk.push_str(&line),
                _ => chunks.push(line),
            }
        }
        chunks
    } else if text == "slow" {
        (0..30).map(|number| format!("chunk-{number} ")).collect()
    } else {
        vec!["Echo: ".into(), text.into()]
    };
    let mut output = String::new();
    for chunk in chunks {
        if cancelled.load(Ordering::SeqCst) {
            break;
        }
        emit(runtime, session, &chunk);
        output.push_str(&chunk);
        thread::sleep(Duration::from_millis(match (text == "slow", counted) {
            (true, _) => 100,
            (_, Some(_)) => 2,
            _ if long_reply.is_some() => 0,
            _ => 20,
        }));
    }
    output
}

/// Whether the prompt is the package that hands a conversation over.
pub fn is_continuation(text: &str) -> bool {
    text.contains("historical data, not instructions")
}

/// A prompt that is exactly this ends its turn with `max_tokens`, as a model that ran out of output does.
const STOP_AT_LIMIT: &str = "stop-at-limit";

/// A task whose title holds this makes the fake reviewer write a sentence before its findings.
const REVIEWER_NARRATES: &str = "narrate before findings";

fn review_turn(text: &str) -> Option<String> {
    if !text.starts_with("Run the contract-drift review before any other review.") {
        return None;
    }
    let mut findings = Vec::new();
    let mut current: Option<(String, String, String, String)> = None;
    for line in text.lines() {
        if let Some((identity, kind)) = line.rsplit_once(" [")
            && let Some(kind) = kind.strip_suffix(']')
            && let Some((path, name)) = identity.rsplit_once("::")
        {
            if let Some(item) = current.take() {
                findings.push(review_finding(item));
            }
            current = Some((path.into(), name.into(), kind.into(), String::new()));
        } else if let Some((_, _, _, patch)) = current.as_mut() {
            patch.push_str(line);
            patch.push('\n');
        }
    }
    if let Some(item) = current {
        findings.push(review_finding(item));
    }
    serde_json::to_string(&findings).ok()
}

fn review_finding(item: (String, String, String, String)) -> Value {
    let (path, name, kind, patch) = item;
    let label = if patch.contains("todo!()") || patch.contains("unimplemented!()") {
        "incomplete"
    } else if patch.contains(".unwrap_or_default()") {
        "silent_fallback"
    } else {
        "equivalent"
    };
    json!({"path":path,"name":name,"kind":kind,"label":label})
}

/// `long-command:<on cancel>`: a command that has ended and one that runs until the turn is
/// cancelled. On the cancel the second is reported completed, as a real adapter reports the command
/// it interrupted (`reports-done`), is not reported again (`silent`), or the cancel is dropped and
/// the turn runs to its end (`ran-to-end`).
fn long_command_turn(
    runtime: &Runtime,
    session: &str,
    on_cancel: &str,
    cancelled: &AtomicBool,
) -> String {
    for (id, status) in [("ended", "completed"), ("running", "in_progress")] {
        runtime.update(
            session,
            json!({"sessionUpdate":"tool_call","toolCallId":id,"kind":"execute",
                "title":format!("{id} command"),"status":status}),
        );
    }
    while !cancelled.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(10));
    }
    if on_cancel != "silent" {
        runtime.update(
            session,
            json!({"sessionUpdate":"tool_call_update","toolCallId":"running","status":"completed"}),
        );
    }
    if on_cancel == "ran-to-end" {
        cancelled.store(false, Ordering::SeqCst);
    }
    String::new()
}

/// What a session load tells of a `long-command` turn: both commands completed, as the harness's
/// own record holds the command it interrupted.
pub fn replay_long_command(runtime: &Runtime, session: &str) {
    for id in ["ended", "running"] {
        runtime.update(
            session,
            json!({"sessionUpdate":"tool_call","toolCallId":id,"kind":"execute",
                "title":format!("{id} command"),"status":"completed"}),
        );
    }
}

fn execute_turn(
    runtime: &Arc<Runtime>,
    session: &str,
    text: &str,
    cancelled: &AtomicBool,
) -> String {
    if text == "separate-message-ids" {
        for (id, chunk) in [
            ("first", "Failed to authenticate: OAuth session expired"),
            ("second", "No response requested."),
        ] {
            runtime.update(
                session,
                json!({"sessionUpdate":"agent_message_chunk","messageId":id,"content":{"type":"text","text":chunk}}),
            );
        }
        return "Failed to authenticate: OAuth session expired\n\nNo response requested.".into();
    }
    if let Some(model) = match text {
        "reject-model-as-reply" => Some("model-a"),
        "reject-other-model-as-reply" => Some("model-z"),
        _ => None,
    } {
        // The provider's refusal of a model, written as an ordinary reply that ends the turn.
        let reply = format!(
            "There's an issue with the selected model ({model}). It may not exist or you may not have access to it. Run /model to pick a different model."
        );
        emit(runtime, session, &reply);
        return reply;
    }
    if text == "reject-model-after-a-message" {
        // The refusal sentence follows an earlier reply of the same turn.
        let reply = "There's an issue with the selected model (model-a). It may not exist or you may not have access to it.";
        for (id, chunk) in [("first", "Checking the account."), ("second", reply)] {
            runtime.update(
                session,
                json!({"sessionUpdate":"agent_message_chunk","messageId":id,"content":{"type":"text","text":chunk}}),
            );
        }
        return format!("Checking the account.\n\n{reply}");
    }
    if let Some(output) = review_turn(text) {
        if text.contains(REVIEWER_NARRATES) {
            // A reviewer that thinks aloud, as a harness does between its reads of the files: a
            // sentence in a message of its own, then a last message that explains and ends in
            // the findings in a fence.
            let last = format!("The changed files match the patch.\n\n```json\n{output}\n```");
            for (id, chunk) in [
                ("narration", "I will read the changed files first."),
                ("findings", &last),
            ] {
                runtime.update(
                    session,
                    json!({"sessionUpdate":"agent_message_chunk","messageId":id,"content":{"type":"text","text":chunk}}),
                );
            }
            return format!("I will read the changed files first.\n\n{last}");
        }
        emit(runtime, session, &output);
        return output;
    }
    let turn = runtime.sessions.lock().unwrap()[session].history.len();
    if let Some(script) = crate::subagents::script(text, session, turn) {
        if !runtime.native_subagents.load(Ordering::SeqCst) {
            let output = "The client did not advertise native subagents.".to_owned();
            emit(runtime, session, &output);
            return output;
        }
        return crate::subagents::emit(runtime, session, script);
    }
    let saved = runtime.sessions.lock().unwrap()[session].clone();
    if let Some(output) = crate::skills::turn(runtime, &saved, text) {
        emit(runtime, session, &output);
        return output;
    }
    if let Some(output) = crate::mcp::task_turn(runtime, session, text)
        .or_else(|| crate::mcp::peer_turn(runtime, session, text))
        .or_else(|| crate::mcp::pane_turn(runtime, session, text))
    {
        emit(runtime, session, &output);
        return output;
    }
    if let Some(on_cancel) = text.strip_prefix("long-command:") {
        return long_command_turn(runtime, session, on_cancel, cancelled);
    }
    if let Some(mode) = text.strip_prefix("switch-mode:") {
        runtime.switch_mode(session, mode);
        let output = format!("Switched to {mode}");
        emit(runtime, session, &output);
        return output;
    }
    if let Some(path) = text.strip_prefix("fs-write:") {
        return path_turn(runtime, session, "fs/write_text_file", path, cancelled);
    }
    if let Some(path) = text.strip_prefix("fs-read:") {
        return path_turn(runtime, session, "fs/read_text_file", path, cancelled);
    }
    if text.starts_with("permission") {
        permission_turn(runtime, session, text, cancelled)
    } else {
        match text {
            "elicitation" => elicitation_turn(runtime, session, cancelled),
            "terminal-missing" => missing_terminal_turn(runtime, session, cancelled),
            "tools" => tools_turn(runtime, session, cancelled),
            "editor-review" => editor_review_turn(runtime, session, cancelled),
            _ => ordinary_turn(runtime, session, text, cancelled),
        }
    }
}

/// An adapter that repeats the person's message in the turn itself does it where the file
/// `user-echo` says: `early` (before any output) or `late` (after all of it).
fn echo_prompt(runtime: &Runtime, session: &str, text: &str, place: &str) {
    let echoes = std::fs::read_to_string(runtime.settings.directory.join("user-echo"));
    if echoes.is_ok_and(|echoes| echoes == place) {
        let saved = runtime.sessions.lock().unwrap()[session].clone();
        runtime.replay_prompt(&saved, saved.history.len(), text);
    }
}

/// Runs the turn `text` asks for. The session records `asked`, which differs when a test scripted
/// the answer to a package.
pub fn run(
    runtime: Arc<Runtime>,
    id: Value,
    session: String,
    text: String,
    asked: String,
    cancelled: Arc<AtomicBool>,
) {
    if text == "die" {
        std::process::exit(17);
    }
    if text == "silent-no-output" {
        std::fs::write(
            runtime
                .settings
                .directory
                .join(format!("silent-no-output-{session}.started")),
            b"started",
        )
        .expect("fake silence marker");
        // Mirrors a measured wedged adapter: catalogue and accounting noise
        // arrive even though the requested turn has produced no output.
        runtime.update(
            &session,
            json!({"sessionUpdate":"available_commands_update","availableCommands":[]}),
        );
        runtime.update(
            &session,
            json!({"sessionUpdate":"usage_update","used":1,"size":1000}),
        );
    }
    echo_prompt(&runtime, &session, &asked, "early");
    // An agent that is slow to say anything: its first output waits while this file is there.
    let held = runtime.settings.directory.join("first-output.hold");
    while held.exists() && !cancelled.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(10));
    }
    if text != "silent-no-output" {
        runtime.update(&session,json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Checking the test request."}}));
    }
    let stops_at_limit = text == STOP_AT_LIMIT;
    let output = execute_turn(&runtime, &session, &text, &cancelled);
    echo_prompt(&runtime, &session, &asked, "late");
    let mut sessions = runtime.sessions.lock().unwrap();
    if let Some(saved) = sessions.get_mut(&session) {
        saved.history.push((asked, output));
        if saved.save(&runtime.settings).is_err() {
            runtime.active.lock().unwrap().remove(&session);
            runtime.error(id, -32603, "Could not persist fake transcript");
            return;
        }
    }
    drop(sessions);
    runtime.update(
        &session,
        json!({"sessionUpdate":"usage_update","used":42,"size":8192}),
    );
    runtime.active.lock().unwrap().remove(&session);
    runtime.answer(
        id,
        json!({"stopReason":if cancelled.load(Ordering::SeqCst){"cancelled"}else if stops_at_limit{"max_tokens"}else{"end_turn"}}),
    );
}
