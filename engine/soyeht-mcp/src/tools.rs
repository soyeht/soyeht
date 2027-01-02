use crate::{
    Error, Result,
    engine::{Detached, EnginePort},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};
use soyeht_protocol::{Role, limits, method, method_family};
use uuid::Uuid;

mod schemas;
use schemas::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskContext {
    pub workspace_id: String,
    pub pane_id: String,
    pub session_generation: u32,
    pub task_id: Option<String>,
    pub attempt: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Audience {
    Agent,
    Chief,
    Both,
}

/// The longest name of a tool or an argument an error repeats back to the model.
const NAME_CHARS: usize = 64;

/// What a `{NAME}` in a description stands for: the generated limit of that name, or a limit
/// of a tool's own argument, so a number a description gives is the one the schema enforces.
const DESCRIBED_LIMITS: &[(&str, usize)] = &[
    ("TASK_EXTERNAL_RETRIES", limits::TASK_EXTERNAL_RETRIES),
    (
        "TASK_EXTERNAL_RETRY_DELAY_SEC",
        limits::TASK_EXTERNAL_RETRY_DELAY_SEC,
    ),
    ("WEB_SNAPSHOT_BYTES", limits::WEB_SNAPSHOT_BYTES),
    ("WEB_FIELD_BYTES", limits::WEB_FIELD_BYTES),
    ("WEB_EVALUATE_BYTES", limits::WEB_EVALUATE_BYTES),
    ("WEB_WAIT_TIMEOUT_MS", limits::WEB_WAIT_TIMEOUT_MS),
    ("WEB_SCREENSHOT_BYTES", limits::WEB_SCREENSHOT_BYTES),
    ("WEB_CONSOLE_ENTRIES", limits::WEB_CONSOLE_ENTRIES),
    ("WEB_NETWORK_ENTRIES", limits::WEB_NETWORK_ENTRIES),
    ("WEB_READ_SCREENS", limits::WEB_READ_SCREENS),
    ("WEB_READ_SCREENS_DEFAULT", limits::WEB_READ_SCREENS_DEFAULT),
    ("WEB_TYPE_TEXT_BYTES", schemas::WEB_TYPE_TEXT_BYTES),
    ("WEB_KEY_CHARS", schemas::WEB_KEY_CHARS),
    ("WEB_SCROLL_DELTA", schemas::WEB_SCROLL_DELTA),
];

/// `text` with each `{NAME}` of [`DESCRIBED_LIMITS`] replaced by its value.
fn filled(text: &str) -> String {
    DESCRIBED_LIMITS
        .iter()
        .fold(text.to_owned(), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), &value.to_string())
        })
}

struct Tool {
    name: &'static str,
    method: &'static str,
    audience: Audience,
    description: &'static str,
    schema: fn() -> Value,
}

/// What a harness is told a tool does, for the tools two agents talk through: without it a harness
/// takes a tool for one that destroys and reaches the outside, and asks the person each time. A
/// message changes nothing by itself, and goes to a pane of this computer only.
fn hints(method: &str) -> Option<Value> {
    match method {
        method::AGENT_LIST | method::AGENT_MESSAGE_STATUS => {
            Some(json!({"readOnlyHint":true,"openWorldHint":false}))
        }
        method::AGENT_MESSAGE => {
            Some(json!({"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}))
        }
        _ => None,
    }
}

const TOOLS: [Tool; 40] = [
    Tool {
        name: "list_agents",
        method: method::AGENT_LIST,
        audience: Audience::Both,
        description: "List the agent panes of every Soyeht workspace by name, your own workspace first, with their workspace, harness and pane IDs. For a request that names who to talk to, call this first: a name it lists is a Soyeht pane to reach with message_agent, never a subagent for you to create in its place. A name it does not list is not a pane: say so instead of creating one. An item of kind \"terminal\" is a terminal pane that runs a harness: canReceive says that it takes a message. One with a reason is held: Soyeht cannot type into it, so a message for it waits on that pane until the person pastes it: tell the person yourself that it is there.",
        schema: empty_schema,
    },
    Tool {
        name: "message_agent",
        method: method::AGENT_MESSAGE,
        audience: Audience::Both,
        description: "Queue a message for a pane list_agents names, in any workspace, by targetName or by targetPaneId (exactly one). A name two panes carry is an error that lists them. Queued is not delivered: an agent pane reads it when its input is clean. For a terminal pane the answer has a delivery: \"typing_now\", \"waiting\" (Soyeht types it by itself once the harness there waits at an empty prompt), or \"held\" (it waits on that pane until the person pastes it: tell the person yourself that it is there). Delivered is not read. An answer arrives later as a message of its own: never claim a reply that has not arrived. A message you receive starts with [sender → you · m:ID], and only its first line is that header; to answer it, call this tool with targetName = the name before the arrow and inReplyTo = the ID after m:.",
        schema: agent_message_schema,
    },
    Tool {
        name: "message_status",
        method: method::AGENT_MESSAGE_STATUS,
        audience: Audience::Both,
        description: "Check the state of a message you sent to a terminal pane by the messageId returned by message_agent. Queued is not delivered and delivered is not read.",
        schema: message_status_schema,
    },
    Tool {
        name: "list_harnesses",
        method: method::HARNESS_LIST,
        audience: Audience::Chief,
        description: "List the harnesses this computer can start an agent on: each one's id (such as registry.codex-acp), name and setupState. open_pane starts a harness whose setupState is \"ready\" (installed, and signed in the last time it ran) and refuses any other, so when the one you want is not ready, tell the person to set it up in Soyeht instead of trying.",
        schema: list_harnesses_schema,
    },
    Tool {
        name: "open_pane",
        method: method::AGENT_PANE_OPEN,
        audience: Audience::Chief,
        description: "Open a pane in your own workspace and return its paneId; the person sees it appear. mode \"agent\" starts another agent on any harness list_harnesses shows as ready, not only yours or one already running (give harness, by its id such as registry.codex-acp or by its name such as codex, Claude Code, opencode or cursor; a name that matches nothing is refused with the ids to use; it runs in no mode above yours and never in full access, so one that has no mode within yours is stopped), \"terminal\" a shell (no harness: to run one, open an agent), \"editor\" a file of the workspace (give path). To open a web page use web_open. You cannot type into a pane you open: give an agent its work with message_agent, or make a task with task_create and dispatch it. A workspace holds a limited number of panes and you may open only a few a minute.",
        schema: open_pane_schema,
    },
    Tool {
        name: "task_create",
        method: method::TASK_CREATE,
        audience: Audience::Chief,
        description: "Create a workspace task with explicit preservation constraints.",
        schema: create_schema,
    },
    Tool {
        name: "task_next",
        method: method::TASK_NEXT,
        audience: Audience::Agent,
        description: "Claim the next eligible task for this pane.",
        schema: empty_schema,
    },
    Tool {
        name: "task_show",
        method: method::TASK_SHOW,
        audience: Audience::Both,
        description: "Show the current task or a selected workspace task.",
        schema: task_selector_schema,
    },
    Tool {
        name: "task_list",
        method: method::TASK_LIST,
        audience: Audience::Chief,
        description: "List workspace tasks.",
        schema: list_schema,
    },
    Tool {
        name: "task_update",
        method: method::TASK_UPDATE,
        audience: Audience::Both,
        description: "Update task fields using its current version. howToVerify and mustNotChange are offered to the chief only: an executor does not rewrite how its own task is judged.",
        schema: update_schema,
    },
    Tool {
        name: "task_comment",
        method: method::TASK_COMMENT,
        audience: Audience::Both,
        description: "Add a durable task comment.",
        schema: comment_schema,
    },
    Tool {
        name: "task_subitem_add",
        method: method::TASK_SUBITEM_ADD,
        audience: Audience::Agent,
        description: "Add a task subitem before executing it.",
        schema: subitem_add_schema,
    },
    Tool {
        name: "task_subitem_done",
        method: method::TASK_SUBITEM_DONE,
        audience: Audience::Agent,
        description: "Mark one task subitem as done.",
        schema: subitem_done_schema,
    },
    Tool {
        name: "task_block",
        method: method::TASK_BLOCK,
        audience: Audience::Agent,
        description: "Block the task and say why. type dependency: the task waits for dependencyTaskId and returns to the workspace list when that task completes. type missing_information: the person is asked and the task waits for the answer. type external_error (network, quota): the engine prompts you to retry after {TASK_EXTERNAL_RETRY_DELAY_SEC} seconds, up to {TASK_EXTERNAL_RETRIES} times, and then the person is asked; do not retry in the same turn.",
        schema: block_schema,
    },
    Tool {
        name: "task_release",
        method: method::TASK_RELEASE,
        audience: Audience::Agent,
        description: "Return the current task to the workspace list.",
        schema: release_schema,
    },
    Tool {
        name: "task_request_review",
        method: method::TASK_REQUEST_REVIEW,
        audience: Audience::Agent,
        description: "Start the independent review of the task once every subitem is done: a reviewer labels each public function, handler and protocol message you changed. This does not complete the task: call task_complete next, because the review closes only when it has your summary and declarations.",
        schema: release_schema,
    },
    Tool {
        name: "task_complete",
        method: method::TASK_COMPLETE,
        audience: Audience::Agent,
        description: "Call after task_request_review (before it the call is refused). Give the summary, the contract changes you made and the edits outside the task's scope; both lists may be empty but must be present. The task completes when the reviewer has labelled every changed surface and your declarations cover each label that needs one; otherwise the task comes back to you with one line per surface, and you request review again.",
        schema: complete_schema,
    },
    Tool {
        name: "task_dispatch",
        method: method::TASK_DISPATCH,
        audience: Audience::Chief,
        description: "Dispatch a task with an executor preset.",
        schema: dispatch_schema,
    },
    Tool {
        name: "task_unblock",
        method: method::TASK_UNBLOCK,
        audience: Audience::Chief,
        description: "Remove a task block with a recorded reason.",
        schema: unblock_schema,
    },
    Tool {
        name: "loop_set",
        method: method::LOOP_SET,
        audience: Audience::Both,
        description: "Run prompt in this pane every interval seconds while the pane is idle. maxRounds is the number of rounds after which the loop stops, whatever stopWhen says; 0 means no round limit. stopWhen three_empty also stops it after three rounds in a row in which task_next found no task; round_limit and explicit_off add no stop of their own. enabled false stops the loop.",
        schema: loop_schema,
    },
    Tool {
        name: "report_problem",
        method: method::AGENT_REPORT_PROBLEM,
        audience: Audience::Both,
        description: "Tell the person that your task or this environment looks broken: a tool that keeps failing, a limit you reached, an instruction you cannot follow, a program that is missing. Say what is broken and what you tried; never put a secret or the contents of a file in it. It needs no task. Nobody answers during this run, so go on with what you can. kind is one of tool_failed, limit_reached, instruction_unclear, environment_broken, other.",
        schema: report_problem_schema,
    },
    Tool {
        name: "writing_structure",
        method: method::WRITING_STRUCTURE,
        audience: Audience::Both,
        description: "Read the structure of an open writing document: its slides, scenes, elements, line variants, beat cards and word count. Needs the fileId and the revision you read it at.",
        schema: writing_structure_schema,
    },
    Tool {
        name: "writing_variant_add",
        method: method::WRITING_VARIANT_ADD,
        audience: Audience::Both,
        description: "Add one alternate take to a screenplay line for the writer to choose.",
        schema: writing_variant_add_schema,
    },
    Tool {
        name: "web_open",
        method: method::WEB_OPEN,
        audience: Audience::Both,
        description: "Open or focus a web pane in the bound workspace and return its paneId. Give url, or path: a file of the project, relative to the workspace folder (an HTML page you wrote), which Soyeht serves read-only to the pane and reloads when a file the page loaded changes; you start no server. The page's script can read every file below the file's folder that has no part starting with a dot, so a file at the project root exposes the whole project to it; it runs sandboxed (no cookies, no storage), can fetch nothing but those files (WebRTC and DNS are not covered by that), and the pane cannot navigate away from it. The pane's address carries a secret token. An address that a web pane already shows returns that pane, which is how to get the paneId of a page the person has open; every other web tool needs a paneId. A pane that is not incognito is opened the way web_navigate goes to an address: if the site has a signed-in session in Soyeht the person is asked first, and the call waits for the answer for about 70 seconds at most; a denied or failed open leaves no pane.",
        schema: web_open_schema,
    },
    Tool {
        name: "web_navigate",
        method: method::WEB_NAVIGATE,
        audience: Audience::Both,
        description: "Navigate a web pane to a URL or through its local history.",
        schema: web_navigate_schema,
    },
    Tool {
        name: "web_snapshot",
        method: method::WEB_SNAPSHOT,
        audience: Audience::Both,
        description: "Read a snapshot of a visible web pane: its controls, headings, text and link addresses, at most {WEB_SNAPSHOT_BYTES} bytes. Needs the paneId from web_open.",
        schema: web_snapshot_schema,
    },
    Tool {
        name: "web_click",
        method: method::WEB_CLICK,
        audience: Audience::Both,
        description: "Click an element reference from the latest web snapshot.",
        schema: web_ref_schema,
    },
    Tool {
        name: "web_type",
        method: method::WEB_TYPE,
        audience: Audience::Both,
        description: "Type text of at most {WEB_TYPE_TEXT_BYTES} bytes into an element reference.",
        schema: web_type_schema,
    },
    Tool {
        name: "web_press",
        method: method::WEB_PRESS,
        audience: Audience::Both,
        description: "Send one key name (at most {WEB_KEY_CHARS} characters) to a web pane.",
        schema: web_press_schema,
    },
    Tool {
        name: "web_hover",
        method: method::WEB_HOVER,
        audience: Audience::Both,
        description: "Hover an element reference from the latest web snapshot.",
        schema: web_ref_schema,
    },
    Tool {
        name: "web_select",
        method: method::WEB_SELECT,
        audience: Audience::Both,
        description: "Select a value of at most {WEB_FIELD_BYTES} bytes in a referenced web control.",
        schema: web_select_schema,
    },
    Tool {
        name: "web_scroll",
        method: method::WEB_SCROLL,
        audience: Audience::Both,
        description: "Scroll a web pane or a referenced element by dx and dy, each between -{WEB_SCROLL_DELTA} and {WEB_SCROLL_DELTA}.",
        schema: web_scroll_schema,
    },
    Tool {
        name: "web_wait",
        method: method::WEB_WAIT,
        audience: Audience::Both,
        description: "Wait for text, a selector or network idle, for at most timeoutMs, which is at most {WEB_WAIT_TIMEOUT_MS} milliseconds (text and selector up to {WEB_FIELD_BYTES} bytes each).",
        schema: web_wait_schema,
    },
    Tool {
        name: "web_evaluate",
        method: method::WEB_EVALUATE,
        audience: Audience::Both,
        description: "Evaluate page code of at most {WEB_EVALUATE_BYTES} bytes after a separate human permission.",
        schema: web_evaluate_schema,
    },
    Tool {
        name: "web_screenshot",
        method: method::WEB_SCREENSHOT,
        audience: Audience::Both,
        description: "Capture a screenshot of a visible web pane, at most {WEB_SCREENSHOT_BYTES} bytes. With fullPage it covers at most the read limit of screens and endOfPage says whether the page ended.",
        schema: web_screenshot_schema,
    },
    Tool {
        name: "web_read",
        method: method::WEB_READ,
        audience: Audience::Both,
        description: "Read a web pane like a person: scroll down natively for a number of screens, then return one stitched image plus the visible text and links. screens defaults to {WEB_READ_SCREENS_DEFAULT} and is at most {WEB_READ_SCREENS}. Needs the paneId from web_open.",
        schema: web_read_schema,
    },
    Tool {
        name: "web_console",
        method: method::WEB_CONSOLE,
        audience: Audience::Both,
        description: "Read console metadata (the latest {WEB_CONSOLE_ENTRIES} entries are kept) without page or transport bodies.",
        schema: web_since_schema,
    },
    Tool {
        name: "web_network",
        method: method::WEB_NETWORK,
        audience: Audience::Both,
        description: "Read network metadata (the latest {WEB_NETWORK_ENTRIES} entries are kept) without headers or bodies.",
        schema: web_since_schema,
    },
    Tool {
        name: "web_resize",
        method: method::WEB_RESIZE,
        audience: Audience::Both,
        description: "Resize a visible web pane using a preset or explicit dimensions.",
        schema: web_resize_schema,
    },
    Tool {
        name: "web_close",
        method: method::WEB_CLOSE,
        audience: Audience::Both,
        description: "Close a visible web pane.",
        schema: web_pane_schema,
    },
];

impl Service<Detached> {
    /// The service of a program outside a Soyeht pane, which is told it has no tools.
    pub fn outside() -> Self {
        Self {
            engine: Detached(Role::Agent),
            scope: Scope::Outside,
            next_task_key: new_key(),
        }
    }
}

/// Whose tools a server offers.
enum Scope {
    /// An agent pane of a workspace, with the tools of its role.
    Pane(TaskContext),
    /// A terminal pane (ADR 0165): the person started a harness in it. It can look up the other
    /// panes and message them, and nothing else, because the pane has no task and no session of
    /// its own.
    Terminal,
    /// A program started outside a Soyeht pane, whose harness the person runs anywhere: no
    /// tools, and no error either.
    Outside,
}

impl Scope {
    fn offers(&self, tool: &Tool) -> bool {
        match self {
            Self::Pane(_) => true,
            Self::Terminal => matches!(
                tool.method,
                method::AGENT_LIST | method::AGENT_MESSAGE | method::AGENT_MESSAGE_STATUS
            ),
            Self::Outside => false,
        }
    }
}

pub struct Service<P> {
    engine: P,
    scope: Scope,
    /// The key of every `task_next` until the engine answers one: a call that had no answer may have
    /// claimed a task, and only the same key tells which.
    next_task_key: String,
}

fn new_key() -> String {
    Uuid::new_v4().to_string()
}

impl<P: EnginePort> Service<P> {
    pub fn new(engine: P, context: TaskContext) -> Self {
        Self {
            engine,
            scope: Scope::Pane(context),
            next_task_key: new_key(),
        }
    }

    /// The service of a terminal pane, whose `engine` connection the binding in the pane's
    /// environment opened.
    pub fn terminal(engine: P) -> Self {
        Self {
            engine,
            scope: Scope::Terminal,
            next_task_key: new_key(),
        }
    }

    pub fn list(&self) -> Value {
        let tools = TOOLS
            .iter()
            .filter(|tool| self.scope.offers(tool) && allowed(self.engine.role(), tool.audience))
            .map(|tool| {
                let mut listed = json!({"name":tool.name,"description":filled(tool.description),"inputSchema":schema_for(tool, self.engine.role())});
                if let Some(hints) = hints(tool.method) {
                    listed["annotations"] = hints;
                }
                listed
            })
            .collect::<Vec<_>>();
        json!({"tools":tools})
    }

    pub fn call(&mut self, name: &str, arguments: Value) -> Result<Value> {
        self.call_while(name, arguments, &mut || true)
    }

    /// [`Self::call`] of an agent that may have cancelled: work it is not told of is asked for with
    /// the same key again.
    pub(crate) fn call_while(
        &mut self,
        name: &str,
        arguments: Value,
        still_waiting: &mut dyn FnMut() -> bool,
    ) -> Result<Value> {
        let tool = TOOLS
            .iter()
            .find(|tool| tool.name == name)
            .ok_or_else(|| Error::UnknownTool(name.chars().take(NAME_CHARS).collect()))?;
        if !self.scope.offers(tool) || !allowed(self.engine.role(), tool.audience) {
            return Err(Error::ToolForbidden(tool.name));
        }
        let params = self.parameters(tool, arguments)?;
        let response = self.engine.request_with_attachment(tool.method, params);
        if tool.method == method::TASK_NEXT && !still_waiting() {
            return Ok(Value::Null);
        }
        if tool.method == method::TASK_NEXT && matches!(response, Ok(_) | Err(Error::Remote(_))) {
            self.next_task_key = new_key();
        }
        let response = response?;
        self.sync_task_context(tool.method, &response.value);
        let text = serde_json::to_string(&response.value)?;
        let mut content = vec![json!({"type":"text","text":text})];
        if let Some(attachment) = response.attachment {
            if attachment.bytes.len() <= limits::WEB_AGENT_IMAGE_BYTES {
                content.push(json!({
                    "type":"image",
                    "data":STANDARD.encode(attachment.bytes),
                    "mimeType":attachment.reference.mime_type
                }));
            } else {
                // A harness drops its connection on a message longer than its protocol allows,
                // and carries the image in it as base64 and may carry it twice: a picture over
                // the limit (a host that does not keep to it) is left out, and the agent is told.
                let note = if tool.method == method::WEB_SCREENSHOT {
                    "The page picture is larger than a tool result can carry and was left out; \
                     use web_snapshot or web_read for the page, or web_screenshot with \
                     fullPage: false."
                } else {
                    "The page picture is larger than a tool result can carry and was left out; \
                     the text and links hold the page."
                };
                content.push(json!({"type":"text","text":note}));
            }
        }
        Ok(json!({
            "content":content,
            "structuredContent":response.value,
            "isError":false
        }))
    }

    fn sync_task_context(&mut self, method: &str, result: &Value) {
        let Scope::Pane(context) = &mut self.scope else {
            return;
        };
        match method {
            method::TASK_NEXT => {
                if let Some(task) = result.get("task")
                    && let Some(task_id) = task["taskId"].as_str()
                    && let Some(attempt) = task["currentAttempt"].as_u64()
                    && let Ok(attempt) = u32::try_from(attempt)
                {
                    context.task_id = Some(task_id.to_owned());
                    context.attempt = Some(attempt);
                }
            }
            method::TASK_RELEASE => {
                context.task_id = None;
                context.attempt = None;
            }
            method::TASK_COMPLETE if result["task"]["state"] == "completed" => {
                context.task_id = None;
                context.attempt = None;
            }
            _ => {}
        }
    }

    /// The agent pane this server speaks for. A tool that needs it is never offered by another
    /// scope, so the error is for a tool added without that being true.
    fn context(&self, tool: &'static str) -> Result<&TaskContext> {
        match &self.scope {
            Scope::Pane(context) => Ok(context),
            Scope::Terminal | Scope::Outside => Err(Error::TaskContextRequired(tool)),
        }
    }

    fn parameters(&self, tool: &Tool, arguments: Value) -> Result<Value> {
        let mut params = arguments.as_object().cloned().ok_or_else(|| {
            Error::InvalidArguments(format!("`{}` takes its arguments as one object", tool.name))
        })?;
        let schema = (tool.schema)();
        let properties = schema["properties"].as_object().ok_or_else(|| {
            Error::InvalidArguments(format!("`{}` declares no arguments", tool.name))
        })?;
        let role_schema = schema_for(tool, self.engine.role());
        if let Some(unknown) = params.keys().find(|name| !properties.contains_key(*name)) {
            let known = role_schema["properties"]
                .as_object()
                .map(|properties| properties.keys().cloned().collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
            return Err(Error::InvalidArguments(format!(
                "`{}` has no argument `{}`; it takes: {known}",
                tool.name,
                unknown.chars().take(NAME_CHARS).collect::<String>()
            )));
        }
        if tool.name == "task_update"
            && self.engine.role() == &Role::Agent
            && let Some(name) = CHIEF_ONLY_UPDATES
                .iter()
                .find(|name| params.contains_key(**name))
        {
            return Err(Error::InvalidArguments(format!(
                "`task_update` takes `{name}` from the chief only: an executor does not change how its own task is judged"
            )));
        }
        let missing = missing_required(&role_schema, &params);
        if !missing.is_empty() {
            return Err(Error::InvalidArguments(format!(
                "`{}` needs the argument{} {}",
                tool.name,
                if missing.len() == 1 { "" } else { "s" },
                missing.join(", ")
            )));
        }
        if method_family::TASK.contains(&tool.method) || tool.name == "web_open" {
            params.insert(
                "workspaceId".into(),
                json!(self.context(tool.name)?.workspace_id),
            );
        }
        if mutating(tool.method) {
            let key = match tool.method {
                method::TASK_NEXT => self.next_task_key.clone(),
                _ => new_key(),
            };
            params.insert("idempotencyKey".into(), json!(key));
        }
        if tool.name == "loop_set" || tool.name == "task_next" {
            params.insert("paneId".into(), json!(self.context(tool.name)?.pane_id));
        }
        if tool.name == "task_next" {
            params.insert(
                "sessionGeneration".into(),
                json!(self.context(tool.name)?.session_generation),
            );
        }
        if tool.name == "task_block"
            && let Some(kind) = params.remove("type")
        {
            params.insert("kind".into(), kind);
        }
        if self.engine.role() == &Role::Agent && requires_task(tool.name) {
            let context = self.context(tool.name)?;
            let (task_id, attempt) = context
                .task_id
                .as_ref()
                .zip(context.attempt)
                .ok_or(Error::TaskContextRequired(tool.name))?;
            if let Some(given) = params.get("taskId")
                && given.as_str() != Some(task_id.as_str())
            {
                return Err(Error::InvalidArguments(format!(
                    "`{}` can act only on this pane's current task `{task_id}`, not another `taskId`",
                    tool.name
                )));
            }
            params.insert("taskId".into(), json!(task_id));
            params.insert("paneId".into(), json!(context.pane_id));
            params.insert(
                "sessionGeneration".into(),
                json!(context.session_generation),
            );
            params.insert("attempt".into(), json!(attempt));
        }
        let value = Value::Object(params);
        soyeht_protocol::validate::parameters(tool.method, &value).map_err(|_| {
            let field =
                soyeht_protocol::validate::invalid_parameter(tool.method, &value).map(|field| {
                    if tool.name == "task_block" && field == "kind" {
                        "type".to_owned()
                    } else {
                        field
                    }
                });
            let detail = match field {
                Some(field) => format!(" (`{field}`)"),
                None => String::new(),
            };
            Error::InvalidArguments(format!(
                "the arguments of `{}` do not match its schema{detail}: check the type, length \
                 and range of each value against the tool's input schema",
                tool.name
            ))
        })?;
        Ok(value)
    }
}

/// The fields of `task_update` that only the chief writes (the engine refuses them from an executor).
const CHIEF_ONLY_UPDATES: [&str; 2] = ["howToVerify", "mustNotChange"];

/// The names the role's schema requires that `given` lacks.
fn missing_required<'a>(schema: &'a Value, given: &Map<String, Value>) -> Vec<&'a str> {
    schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|name| !given.contains_key(*name))
        .collect()
}

fn schema_for(tool: &Tool, role: &Role) -> Value {
    let mut schema = (tool.schema)();
    if role == &Role::Agent
        && requires_task(tool.name)
        && let Some(properties) = schema["properties"].as_object_mut()
    {
        properties.remove("taskId");
    }
    if role == &Role::Agent
        && tool.name == "task_update"
        && let Some(properties) = schema["properties"].as_object_mut()
    {
        for name in CHIEF_ONLY_UPDATES {
            properties.remove(name);
        }
    }
    if role == &Role::Chief
        && matches!(tool.name, "task_show" | "task_update" | "task_comment")
        && let Some(required) = schema["required"].as_array_mut()
    {
        required.push(json!("taskId"));
    }
    schema
}

fn allowed(role: &Role, audience: Audience) -> bool {
    matches!(
        (role, audience),
        (Role::Agent, Audience::Agent | Audience::Both)
            | (Role::Chief, Audience::Chief | Audience::Both)
    )
}

fn requires_task(name: &str) -> bool {
    matches!(
        name,
        "task_show"
            | "task_update"
            | "task_comment"
            | "task_subitem_add"
            | "task_subitem_done"
            | "task_block"
            | "task_release"
            | "task_request_review"
            | "task_complete"
    )
}

fn mutating(method: &str) -> bool {
    !matches!(
        method,
        method::TASK_SHOW
            | method::AGENT_LIST
            | method::AGENT_MESSAGE_STATUS
            | method::HARNESS_LIST
            | method::TASK_LIST
            | method::WRITING_STRUCTURE
            | method::WEB_SNAPSHOT
            | method::WEB_WAIT
            | method::WEB_SCREENSHOT
            | method::WEB_READ
            | method::WEB_CONSOLE
            | method::WEB_NETWORK
    )
}

#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod tests;
