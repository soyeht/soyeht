use crate::{Error, Result, engine::EnginePort, tools::Service};
use serde_json::{Value, json};
use soyeht_protocol::{Role, handshake::PANE_BINDING_NOT_CURRENT, ndjson::Decoder};
use std::{
    io::{BufRead, Write},
    path::Path,
    sync::{
        Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
};

/// Harnesses may also load the user's own Soyeht servers with the same tool
/// names; only this server speaks for the pane that started it.
const PANE_TOOLS: &str = "These tools act for this agent pane inside its Soyeht workspace. \
To find or message another agent pane of any workspace, use list_agents and message_agent \
from this server, not from another Soyeht server. A prompt that starts with `[from → you · m:ID]` \
is a message from another Soyeht pane: answer it with message_agent, targetName set to that \
name and inReplyTo to the m:ID. If your task or this environment looks broken, say so with \
report_problem: it needs no task and reaches the person.";

/// What the chief of a workspace is told besides [`PANE_TOOLS`], so it knows the tools that make
/// it a chief exist and what to call them (contract 23): a model that never reads the tool list
/// or a skill otherwise says it has no way to open a pane.
const CHIEF_TOOLS: &str = "You are the chief of this workspace. To get work done by another \
agent, call open_pane with mode agent (first call list_harnesses; harness takes an id it lists \
or a name such as codex or claude), or create a task with task_create and dispatch it; to \
read what an agent answered, use list_agents and message_agent. open_pane is one of your tools: \
call it, and do not say it is unavailable before you have tried it.";

/// What a harness shows its model about this server when it runs in a terminal pane (ADR 0165).
const TERMINAL_TOOLS: &str = "These tools act for this Soyeht terminal pane. To find an agent \
pane, or a harness in another terminal pane, of any Soyeht workspace, use list_agents; to message \
one, use message_agent with its name, and message_status to see what became of one to a terminal pane. \
For a request that names who to talk to, call list_agents first and reach a name it lists with \
message_agent, never with a subagent of your own. An answer comes as a prompt of its own, after \
your turn: do not wait for it.";

/// What a harness shows its model about this server when the person started it outside a Soyeht
/// pane, so the harness shows no error and the model knows why there is nothing to call.
const OUTSIDE: &str = "This server offers no tools here: it was not started inside a Soyeht pane. \
Start the harness in a Soyeht terminal pane to look up and message the other panes.";

/// What every harness shows its model about this server. The skills part
/// reaches harnesses that do not load skill folders natively (ADR 0075).
pub fn instructions(skills: &Path, role: &Role) -> String {
    match role {
        Role::Chief => with_skills(&format!("{PANE_TOOLS} {CHIEF_TOOLS}"), skills),
        _ => with_skills(PANE_TOOLS, skills),
    }
}

/// What a harness in a terminal pane is told about this server. It carries no skills part: the
/// skills of ADR 0075 are for agent panes, and ADR 0165 gives a terminal harness only the
/// messaging tools.
pub fn terminal_instructions() -> String {
    TERMINAL_TOOLS.to_owned()
}

/// [`instructions`] for a terminal pane whose binding the engine refused.
pub fn not_current_instructions() -> String {
    format!("This server offers no tools: {PANE_BINDING_NOT_CURRENT}.")
}

/// [`instructions`] for a server outside a Soyeht pane.
pub fn outside_instructions() -> String {
    OUTSIDE.to_owned()
}

fn with_skills(tools: &str, skills: &Path) -> String {
    let skills = skills.display();
    format!(
        "{tools} Soyeht skills are folders in {skills} and in the project's \
.agents/skills, each with a SKILL.md. When a task matches a skill's description, read its \
SKILL.md and follow it. To create a skill, follow {skills}/create-skill/SKILL.md."
    )
}

/// How many requests may wait for the one before them. Past it the input is left unread.
const REQUESTS_WAITING: usize = 64;

/// The ids of the requests not answered yet. A cancelled one is taken out: it is not started, and
/// one that runs already gets no reply.
type Waiting = Mutex<Vec<Value>>;

/// Answers the requests of `input` one at a time, in their order, but a ping at once: a harness that
/// checks on this server while a web page loads would otherwise take it for a dead one.
pub fn serve<P: EnginePort + Send>(
    input: impl BufRead,
    output: impl Write + Send,
    service: Service<P>,
    instructions: &str,
) -> Result<()> {
    let output = &Mutex::new(output);
    let waiting = &Waiting::default();
    thread::scope(|scope| {
        let (requests, queue) = mpsc::sync_channel(REQUESTS_WAITING);
        let answers = scope.spawn(move || answer(queue, service, instructions, waiting, output));
        let read = read(input, requests, waiting, output);
        let answered = answers
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        read.and(answered)
    })
}

/// Hands each request of `input` over, `None` for a line that is not JSON.
fn read(
    mut input: impl BufRead,
    requests: SyncSender<Option<Value>>,
    waiting: &Waiting,
    output: &Mutex<impl Write>,
) -> Result<()> {
    let mut decoder = Decoder::new(0);
    let mut ended_at_boundary = true;
    loop {
        let available = input.fill_buf()?;
        if available.is_empty() {
            break;
        }
        let consumed = available.len().min(8192);
        let bytes = &available[..consumed];
        ended_at_boundary = bytes.last() == Some(&b'\n');
        for record in decoder.push(decoder.next_offset(), bytes)?.lines {
            if record.bytes.trim_ascii().is_empty() {
                continue;
            }
            // ignored: the client is told that the line is not JSON, which is all it says
            let request = serde_json::from_slice::<Value>(&record.bytes).ok();
            if let Some(request) = &request {
                if let Some(id) = pinged(request) {
                    write(output, &json!({"jsonrpc":"2.0","id":id,"result":{}}))?;
                    continue;
                }
                if let Some(id) = known_id(request) {
                    lock(waiting).push(id.clone());
                } else if request["method"] == "notifications/cancelled" {
                    stop_waiting(waiting, &request["params"]["requestId"]);
                }
            }
            if requests.send(request).is_err() {
                // The other side ended, and says why.
                return Ok(());
            }
        }
        input.consume(consumed);
    }
    if !ended_at_boundary || decoder.buffered_len() != 0 {
        return Err(Error::IncompleteLine);
    }
    Ok(())
}

fn answer<P: EnginePort>(
    queue: Receiver<Option<Value>>,
    mut service: Service<P>,
    instructions: &str,
    waiting: &Waiting,
    output: &Mutex<impl Write>,
) -> Result<()> {
    let mut initialized = false;
    for request in queue {
        let Some(request) = request else {
            write(output, &failure(Value::Null, -32700, "Parse error"))?;
            continue;
        };
        let id = known_id(&request).cloned();
        if id.as_ref().is_some_and(|id| !lock(waiting).contains(id)) {
            continue;
        }
        let mut delivered = None;
        let mut still_waiting = || {
            *delivered.get_or_insert_with(|| id.as_ref().is_none_or(|id| stop_waiting(waiting, id)))
        };
        let response = dispatch(
            &mut service,
            &mut initialized,
            instructions,
            request,
            &mut still_waiting,
        );
        if !still_waiting() {
            continue;
        }
        if let Some(response) = response {
            write(output, &response?)?;
        }
    }
    Ok(())
}

/// The id of a ping that can be answered as it is.
fn pinged(request: &Value) -> Option<&Value> {
    known_id(request).filter(|_| request["jsonrpc"] == "2.0" && request["method"] == "ping")
}

/// The id that a request can be cancelled by. One with a bad id is always told so.
fn known_id(request: &Value) -> Option<&Value> {
    request.get("id").filter(|id| valid_id(id))
}

/// Whether the request `id` still waited.
fn stop_waiting(waiting: &Waiting, id: &Value) -> bool {
    let mut waiting = lock(waiting);
    let place = waiting.iter().position(|waits| waits == id);
    place.map(|place| waiting.remove(place)).is_some()
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn write(output: &Mutex<impl Write>, response: &Value) -> Result<()> {
    let mut output = lock(output);
    serde_json::to_writer(&mut *output, response)?;
    output.write_all(b"\n")?;
    Ok(output.flush()?)
}

fn dispatch<P: EnginePort>(
    service: &mut Service<P>,
    initialized: &mut bool,
    instructions: &str,
    request: Value,
    still_waiting: &mut dyn FnMut() -> bool,
) -> Option<Result<Value>> {
    if !request.is_object() {
        return Some(Ok(failure(Value::Null, -32600, "Invalid request")));
    }
    let id = request.get("id")?.clone();
    if request["jsonrpc"] != "2.0" || !valid_id(&id) {
        return Some(Ok(failure(id, -32600, "Invalid request")));
    }
    let Some(method) = request["method"].as_str() else {
        return Some(Ok(failure(id, -32600, "Invalid request")));
    };
    let result = match method {
        "initialize" => {
            *initialized = true;
            Ok(json!({
                "protocolVersion":"2025-11-25",
                "capabilities":{"tools":{"listChanged":false}},
                "serverInfo":{"name":"Soyeht","version":env!("CARGO_PKG_VERSION")},
                "instructions":instructions
            }))
        }
        "tools/list" | "tools/call" if !*initialized => {
            return Some(Ok(failure(id, -32002, "Server not initialized")));
        }
        "tools/list" => Ok(service.list()),
        "tools/call" => {
            let params = &request["params"];
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            params["name"]
                .as_str()
                .ok_or_else(|| {
                    Error::InvalidArguments("a tool call needs the name of a tool".into())
                })
                .and_then(|name| service.call_while(name, arguments, still_waiting))
        }
        _ => return Some(Ok(failure(id, -32601, "Method not found"))),
    };
    Some(Ok(match result {
        Ok(value) => json!({"jsonrpc":"2.0","id":id,"result":value}),
        Err(Error::Remote(remote)) => json!({
            "jsonrpc":"2.0","id":id,"result":{
                "content":[{"type":"text","text":remote.message}],
                "structuredContent":{"kind":remote.data.kind,"detail":remote.data.detail,
                    "retryAfterSec":remote.data.retry_after_sec},
                "isError":true
            }
        }),
        Err(
            error @ (Error::UnknownTool(_)
            | Error::ToolForbidden(_)
            | Error::TaskContextRequired(_)
            | Error::InvalidArguments(_)),
        ) => refused(id, &error.to_string()),
        Err(error @ Error::TimedOut) => {
            soyeht_platform::log::failure("mcp.request_failed", &error);
            refused(id, &error.to_string())
        }
        Err(error) => {
            soyeht_platform::log::failure("mcp.request_failed", &error);
            if method == "tools/call" {
                refused(
                    id,
                    &format!(
                        "The Soyeht engine could not be reached or answered badly ({}). \
                         The call may still have had an effect: check before you repeat it. If \
                         it keeps failing, tell the person",
                        soyeht_platform::log::Failure::failure_kind(&error)
                    ),
                )
            } else {
                failure(id, -32603, "Soyeht service unavailable")
            }
        }
    }))
}

fn valid_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

/// A tool call that failed, as a tool result the model reads (`isError`), with its cause.
fn refused(id: Value, text: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":text}],"isError":true}})
}

fn failure(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::TaskContext;
    use std::io::Cursor;

    struct FakeEngine {
        role: Role,
    }
    impl EnginePort for FakeEngine {
        fn role(&self) -> &Role {
            &self.role
        }
        fn request(&mut self, method: &str, params: Value) -> Result<Value> {
            Ok(json!({"method":method,"paneId":params["paneId"]}))
        }
    }

    /// Serves `input` for an agent pane and returns what the server wrote.
    fn serve_agent(input: impl AsRef<[u8]>) -> Vec<u8> {
        let context = TaskContext {
            workspace_id: "w".into(),
            pane_id: "p".into(),
            session_generation: 4,
            task_id: None,
            attempt: None,
        };
        let mut output = Vec::new();
        let service = Service::new(FakeEngine { role: Role::Agent }, context);
        serve(Cursor::new(input), &mut output, service, PANE_TOOLS).unwrap();
        output
    }

    fn replies(output: Vec<u8>) -> Vec<Value> {
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect()
    }

    #[test]
    fn stdio_server_negotiates_lists_tools_and_returns_structured_results() {
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"task_next\",\"arguments\":{}}}\n"
        );
        let replies = replies(serve_agent(input));
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
        assert!(
            replies[1]["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["name"] == "task_next")
        );
        assert_eq!(
            replies[2]["result"]["structuredContent"]["method"],
            "task.next"
        );
        assert_eq!(replies[2]["result"]["structuredContent"]["paneId"], "p");
    }

    #[test]
    fn a_server_outside_a_pane_answers_the_handshake_with_no_tools_and_says_why() {
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n",
        );
        let mut output = Vec::new();
        let service = Service::outside();
        serve(
            Cursor::new(input),
            &mut output,
            service,
            &outside_instructions(),
        )
        .unwrap();
        let replies = replies(output);
        assert!(
            replies[0]["result"]["instructions"]
                .as_str()
                .unwrap()
                .contains("not started inside a Soyeht pane")
        );
        assert_eq!(replies[1]["result"]["tools"], json!([]));
        assert!(replies[1].get("error").is_none());
    }

    #[test]
    fn instructions_point_every_harness_at_the_skills_store() {
        let text = instructions(Path::new("/data/skills/.agents/skills"), &Role::Agent);
        assert!(text.starts_with(PANE_TOOLS));
        assert!(text.contains("/data/skills/.agents/skills/create-skill/SKILL.md"));
    }

    #[test]
    fn only_the_chief_is_told_it_can_open_panes() {
        let skills = Path::new("/data/skills/.agents/skills");
        assert!(instructions(skills, &Role::Chief).contains("call open_pane"));
        assert!(!instructions(skills, &Role::Agent).contains("open_pane"));
    }

    #[test]
    fn oversized_input_is_discarded_without_hiding_the_next_exact_request() {
        let mut input = vec![b'x'; soyeht_protocol::limits::ACP_MESSAGE_BYTES + 1];
        input.extend_from_slice(
            b"\n{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"ping\",\"params\":{}}\n",
        );
        let output = serve_agent(input);
        let reply: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(reply["id"], 4);
        assert_eq!(reply["result"], json!({}));
    }

    #[test]
    fn a_refused_tool_call_is_a_tool_result_with_its_cause() {
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"task_comment\",\"arguments\":{\"text\":\"x\",\"attempt\":9}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"task_dispatch\",\"arguments\":{}}}\n"
        );
        let replies = replies(serve_agent(input));
        for reply in &replies[1..] {
            assert!(reply.get("error").is_none(), "{reply}");
            assert_eq!(reply["result"]["isError"], true);
        }
        let first = replies[1]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            first.contains("`task_comment` has no argument `attempt`"),
            "{first}"
        );
        let second = replies[2]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(second.contains("not offered to this pane"), "{second}");
    }

    #[test]
    fn malformed_and_early_tool_requests_never_reach_the_engine() {
        let input = concat!(
            "{\"jsonrpc\":\"1.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"task_next\",\"arguments\":{}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"initialize\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"task_next\",\"arguments\":{}}}\n"
        );
        let replies = replies(serve_agent(input));
        assert_eq!(replies[0]["error"]["code"], -32600);
        assert_eq!(replies[1]["error"]["code"], -32002);
        assert_eq!(
            replies[3]["result"]["structuredContent"]["method"],
            "task.next"
        );
    }

    #[test]
    fn mcp_bad_json_blank_lines_and_missing_methods_keep_the_server_running() {
        let input = concat!(
            "\n",
            "{not json\n",
            "42\n",
            "{\"jsonrpc\":\"2.0\",\"id\":5}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"ping\"}\n"
        );
        let replies = replies(serve_agent(input));
        assert_eq!(replies.len(), 4);
        // A ping is answered at once, before or after the others.
        let (pings, replies): (Vec<_>, Vec<_>) =
            replies.into_iter().partition(|reply| reply["id"] == 6);
        assert_eq!(replies[0]["id"], Value::Null);
        assert_eq!(replies[0]["error"]["code"], -32700);
        assert_eq!(replies[1]["id"], Value::Null);
        assert_eq!(replies[1]["error"]["code"], -32600);
        assert_eq!(replies[2]["id"], 5);
        assert_eq!(replies[2]["error"]["code"], -32600);
        assert_eq!(pings[0]["result"], json!({}));
    }

    /// An engine that says when the first call reaches it, and answers none until the ping is answered.
    struct HeldEngine {
        role: Role,
        started: Option<mpsc::Sender<()>>,
        pinged: Receiver<()>,
        keys: std::sync::Arc<Mutex<Vec<String>>>,
    }
    impl EnginePort for HeldEngine {
        fn role(&self) -> &Role {
            &self.role
        }
        fn request(&mut self, method: &str, params: Value) -> Result<Value> {
            if let Some(started) = self.started.take() {
                started.send(()).unwrap();
            }
            assert!(self.pinged.recv().is_err());
            if let Some(key) = params["idempotencyKey"].as_str() {
                lock(&self.keys).push(key.to_owned());
            }
            Ok(json!({
                "method": method,
                "empty": false,
                "willRestartSession": false,
                "task": {"taskId": "WS-1", "currentAttempt": 1}
            }))
        }
    }

    /// Keeps what is written, and lets the engine go at the reply to the request 9.
    struct Watched<'a> {
        written: &'a mut Vec<u8>,
        held: Option<mpsc::Sender<()>>,
    }
    impl Write for Watched<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.written.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            if String::from_utf8_lossy(self.written).contains("\"id\":9") {
                self.held = None;
            }
            Ok(())
        }
    }

    /// The input of a harness that writes `rest` once the engine has the first call.
    struct Paced {
        first: Cursor<String>,
        started: Receiver<()>,
        rest: Cursor<String>,
    }
    impl std::io::Read for Paced {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            let read = self.first.read(bytes)?;
            if read != 0 {
                return Ok(read);
            }
            if self.rest.position() == 0 {
                self.started.recv().unwrap();
            }
            self.rest.read(bytes)
        }
    }

    #[test]
    fn a_ping_is_answered_during_a_call_and_a_cancelled_call_gets_no_reply() {
        let call = |id| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"task_next"}});
        let cancel = |id| json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}});
        let lines = |requests: &[Value]| {
            let lines = requests.iter().map(|line| format!("{line}\n"));
            Cursor::new(lines.collect::<String>())
        };
        let first = lines(&[
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
            call(2),
        ]);
        let rest = lines(&[
            call(3),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"task_show"}}),
            call(4),
            cancel(2),
            cancel(3),
            json!({"jsonrpc":"2.0","method":"notifications/cancelled"}),
            json!({"jsonrpc":"2.0","id":null,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":9,"method":"ping"}),
        ]);
        let (held, pinged) = mpsc::channel();
        let (reached, started) = mpsc::channel();
        let keys = std::sync::Arc::new(Mutex::new(Vec::new()));
        let engine = HeldEngine {
            role: Role::Agent,
            started: Some(reached),
            pinged,
            keys: std::sync::Arc::clone(&keys),
        };
        let context = TaskContext {
            workspace_id: "w".into(),
            pane_id: "p".into(),
            session_generation: 4,
            task_id: None,
            attempt: None,
        };
        let mut written = Vec::new();
        let output = Watched {
            written: &mut written,
            held: Some(held),
        };
        serve(
            std::io::BufReader::new(Paced {
                first,
                started,
                rest,
            }),
            output,
            Service::new(engine, context),
            PANE_TOOLS,
        )
        .unwrap();
        let got = replies(written);
        let ids: Vec<_> = got.iter().map(|reply| reply["id"].clone()).collect();
        assert_eq!(ids, [json!(1), json!(9), json!(5), json!(4), Value::Null]);
        assert_eq!(got[2]["result"]["isError"], true);
        let keys = lock(&keys);
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0], keys[1]);
    }
}
