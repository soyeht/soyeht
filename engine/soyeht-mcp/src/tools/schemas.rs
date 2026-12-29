//! The JSON schema of each tool's arguments, built from small field constructors.

use serde_json::{Map, Value, json};
use soyeht_protocol::{AgentProblemKind, ChiefPaneMode, DriftLabel};

pub(super) fn report_problem_schema() -> Value {
    object(
        fields(&[
            (
                "kind",
                json!({"type":"string","enum":[
                    AgentProblemKind::ToolFailed, AgentProblemKind::LimitReached,
                    AgentProblemKind::InstructionUnclear, AgentProblemKind::EnvironmentBroken,
                    AgentProblemKind::Other]}),
            ),
            (
                "text",
                json!({"type":"string","minLength":1,"maxLength":soyeht_protocol::limits::AGENT_MESSAGE_BYTES}),
            ),
        ]),
        &["kind", "text"],
    )
}

pub(super) fn list_harnesses_schema() -> Value {
    object(fields(&[("limit", integer(1, 64)), ("cursor", id())]), &[])
}

pub(super) fn open_pane_schema() -> Value {
    let mut entries = vec![
        (
            "mode",
            json!({"type":"string","enum":[
                ChiefPaneMode::Agent, ChiefPaneMode::Terminal, ChiefPaneMode::Editor]}),
        ),
        ("name", non_empty_string(256)),
        (
            "path",
            described(
                non_empty_string(soyeht_protocol::limits::EDITOR_PATH_BYTES),
                "An editor pane's file, relative to the workspace folder",
            ),
        ),
    ];
    entries.extend(agent_fields());
    object(fields(&entries), &["mode"])
}

/// The text `web_type` types at most, in bytes.
pub(super) const WEB_TYPE_TEXT_BYTES: usize = 65_536;
/// The longest key name `web_press` sends, in characters.
pub(super) const WEB_KEY_CHARS: usize = 128;
/// The most `web_scroll` moves by along one axis, in either direction.
pub(super) const WEB_SCROLL_DELTA: usize = 1_000_000;

/// What names an agent a chief or a dispatch starts: its harness, model, effort and permission mode.
fn agent_fields() -> [(&'static str, Value); 4] {
    [
        (
            "harness",
            described(
                id(),
                "The harness: its id as list_harnesses shows it (registry.codex-acp), or its name (codex, Claude Code, opencode, cursor)",
            ),
        ),
        ("model", string()),
        ("effort", string()),
        (
            "permissionMode",
            described(
                id(),
                "A mode of that harness, never above the permission mode of your own pane and never full access; name one when the harness has no default",
            ),
        ),
    ]
}

/// What a task's executor is: the workspace's own default, or a harness (with its model, effort
/// and permission mode) the person or the lead names.
fn executor_schema() -> Value {
    let mut entries = vec![(
        "workspaceDefault",
        described(
            boolean(),
            "true runs the task on the workspace's default harness and settings; false uses the fields below",
        ),
    )];
    entries.extend(agent_fields());
    object(fields(&entries), &["workspaceDefault"])
}

pub(super) fn message_status_schema() -> Value {
    object(
        fields(&[(
            "messageId",
            described(
                json!({"type":"string","minLength":1,"maxLength":16}),
                "The ID of the message (m:XXXX or XXXX) returned by message_agent.",
            ),
        )]),
        &["messageId"],
    )
}

pub(super) fn agent_message_schema() -> Value {
    object(
        fields(&[
            (
                "targetName",
                described(
                    id(),
                    "The recipient's name, as list_agents shows it or as it stands before the arrow of a message you received.",
                ),
            ),
            ("targetPaneId", id()),
            (
                "inReplyTo",
                described(
                    json!({"type":"string","minLength":1,"maxLength":16}),
                    "The ID after m: in the header of the message you answer, such as F8C1.",
                ),
            ),
            (
                "text",
                bounded_string(soyeht_protocol::limits::AGENT_MESSAGE_BYTES),
            ),
        ]),
        &["text"],
    )
}

pub(super) fn object(properties: Map<String, Value>, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}

pub(super) fn fields(entries: &[(&str, Value)]) -> Map<String, Value> {
    entries
        .iter()
        .map(|(name, value)| ((*name).into(), value.clone()))
        .collect()
}

fn described(mut schema: Value, description: &str) -> Value {
    schema["description"] = description.into();
    schema
}

pub(super) fn string() -> Value {
    json!({"type":"string"})
}
pub(super) fn id() -> Value {
    json!({"type":"string","minLength":1,"maxLength":128})
}
pub(super) fn bounded_string(max: usize) -> Value {
    json!({"type":"string","maxLength":max})
}
/// A string the protocol refuses when empty, as `name` and `path` of `agent.pane.open`.
fn non_empty_string(max: usize) -> Value {
    json!({"type":"string","minLength":1,"maxLength":max})
}
pub(super) fn boolean() -> Value {
    json!({"type":"boolean"})
}
pub(super) fn integer(minimum: i64, maximum: i64) -> Value {
    json!({"type":"integer","minimum":minimum,"maximum":maximum})
}
pub(super) fn decimal() -> Value {
    json!({"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20})
}
pub(super) fn strings() -> Value {
    json!({"type":"array","items":{"type":"string"}})
}
pub(super) fn empty_schema() -> Value {
    object(Map::new(), &[])
}
pub(super) fn task_selector_schema() -> Value {
    object(fields(&[("taskId", id())]), &[])
}
pub(super) fn release_schema() -> Value {
    object(fields(&[("reason", string())]), &[])
}
pub(super) fn comment_schema() -> Value {
    object(fields(&[("taskId", id()), ("text", string())]), &["text"])
}
pub(super) fn subitem_add_schema() -> Value {
    object(
        fields(&[
            ("text", string()),
            ("agent", id()),
            ("instructions", string()),
        ]),
        &["text"],
    )
}
pub(super) fn subitem_done_schema() -> Value {
    object(fields(&[("subitemId", id())]), &["subitemId"])
}
pub(super) fn unblock_schema() -> Value {
    object(
        fields(&[("taskId", id()), ("reason", string())]),
        &["taskId"],
    )
}

pub(super) fn block_schema() -> Value {
    object(
        fields(&[
            (
                "type",
                json!({"type":"string","enum":["dependency","missing_information","external_error"]}),
            ),
            ("reason", string()),
            ("dependencyTaskId", id()),
        ]),
        &["type", "reason"],
    )
}

pub(super) fn create_schema() -> Value {
    object(
        fields(&[
            ("title", string()),
            ("description", string()),
            ("howToVerify", string()),
            ("mustNotChange", string()),
            ("executor", executor_schema()),
            (
                "priority",
                json!({"type":"string","enum":["urgent","high","medium","low"]}),
            ),
            ("createWorktree", json!({"type":"boolean"})),
            ("permissionMode", id()),
            ("dependencies", strings()),
            ("dispatch", json!({"type":"boolean"})),
            ("raceId", id()),
        ]),
        &["title", "mustNotChange"],
    )
}

pub(super) fn list_schema() -> Value {
    object(
        fields(&[
            (
                "state",
                json!({"type":"string","enum":["todo","in_progress","in_review","completed","cancelled"]}),
            ),
            ("limit", json!({"type":"integer","minimum":1,"maximum":200})),
            ("cursor", id()),
        ]),
        &["limit"],
    )
}

pub(super) fn update_schema() -> Value {
    object(
        fields(&[
            ("taskId", id()),
            ("version", json!({"type":"integer","minimum":0})),
            ("title", string()),
            ("description", string()),
            ("howToVerify", string()),
            ("mustNotChange", string()),
            (
                "priority",
                json!({"type":"string","enum":["urgent","high","medium","low"]}),
            ),
            ("dependencies", strings()),
        ]),
        &["version"],
    )
}

/// The labels of the drift review that need a declaration: a change the reviewer labels with one
/// of these is returned unless `contractChanges` names it with the same label (contract 03).
const DECLARED_LABELS: [DriftLabel; 5] = [
    DriftLabel::InputGating,
    DriftLabel::SilentFallback,
    DriftLabel::ErrorHandling,
    DriftLabel::ReturnShape,
    DriftLabel::ExternalEffects,
];

pub(super) fn complete_schema() -> Value {
    object(
        fields(&[
            (
                "summary",
                described(string(), "What you did, for the person who reads the task."),
            ),
            (
                "contractChanges",
                described(
                    json!({"type":"array","items":object(
                        fields(&[
                            ("path", string()),
                            ("name", string()),
                            (
                                "label",
                                json!({"type":"string","enum":DECLARED_LABELS}),
                            ),
                            ("contractRef", string()),
                        ]),
                        &["path", "name", "label", "contractRef"],
                    )}),
                    "One entry for each public function, handler or protocol message whose behaviour you changed: input_gating (a check on inputs added or removed), silent_fallback (an input or an error replaced by a default), error_handling (a different error kind, or one now caught or wrapped), return_shape (the type or structure of the result changed), external_effects (files, network, database, logs or shared state changed). The reviewer judges the code on its own and the entry counts only when its path, name and label are the reviewer's; contractRef is a file under docs/contracts/ or docs/adr/ changed in the same patch. Empty if no behaviour changed.",
                ),
            ),
            (
                "outOfScopeEdits",
                described(
                    json!({"type":"array","items":{"type":"object","required":["path","reason"]}}),
                    "Each file you changed outside what the task asked, with the reason. Empty if none.",
                ),
            ),
        ]),
        &["summary", "contractChanges", "outOfScopeEdits"],
    )
}

pub(super) fn dispatch_schema() -> Value {
    object(
        fields(&[("taskId", id()), ("preset", executor_schema())]),
        &["taskId", "preset"],
    )
}

pub(super) fn loop_schema() -> Value {
    object(
        fields(&[
            ("prompt", string()),
            ("interval", json!({"type":"integer","minimum":0})),
            ("maxRounds", json!({"type":"integer","minimum":0})),
            (
                "stopWhen",
                json!({"type":"string","enum":["round_limit","three_empty","explicit_off"]}),
            ),
            ("enabled", json!({"type":"boolean"})),
        ]),
        &["prompt", "interval", "maxRounds", "stopWhen", "enabled"],
    )
}

pub(super) fn writing_structure_schema() -> Value {
    object(
        fields(&[("fileId", id()), ("revision", decimal())]),
        &["fileId", "revision"],
    )
}

pub(super) fn writing_variant_add_schema() -> Value {
    object(
        fields(&[
            ("fileId", id()),
            ("lineId", id()),
            ("baseRevision", decimal()),
            (
                "text",
                bounded_string(soyeht_protocol::limits::WRITING_VARIANT_BYTES),
            ),
        ]),
        &["fileId", "lineId", "baseRevision", "text"],
    )
}

pub(super) fn web_open_schema() -> Value {
    object(
        fields(&[
            (
                "url",
                json!({"type":"string","minLength":1,"maxLength":soyeht_protocol::limits::WEB_FIELD_BYTES}),
            ),
            (
                "path",
                json!({"type":"string","minLength":1,"maxLength":soyeht_protocol::limits::WEB_FIELD_BYTES,
                    "description":"A file of the workspace, relative to its folder, shown as a page; give this or url"}),
            ),
            ("workspaceId", id()),
            ("newPane", boolean()),
            ("incognito", boolean()),
            ("mode", json!({"type":"string","enum":["structured"]})),
        ]),
        &[],
    )
}

pub(super) fn web_navigate_schema() -> Value {
    object(
        fields(&[
            ("paneId", id()),
            (
                "url",
                json!({"type":"string","minLength":1,"maxLength":soyeht_protocol::limits::WEB_FIELD_BYTES}),
            ),
            (
                "action",
                json!({"type":"string","enum":["back","forward","reload"]}),
            ),
        ]),
        &["paneId"],
    )
}

pub(super) fn web_pane_schema() -> Value {
    object(fields(&[("paneId", id())]), &["paneId"])
}

pub(super) fn web_snapshot_schema() -> Value {
    object(
        fields(&[("paneId", id()), ("screenshot", boolean())]),
        &["paneId"],
    )
}

pub(super) fn web_ref_schema() -> Value {
    object(
        fields(&[("paneId", id()), ("ref", id())]),
        &["paneId", "ref"],
    )
}

pub(super) fn web_type_schema() -> Value {
    object(
        fields(&[
            ("paneId", id()),
            ("ref", id()),
            ("text", bounded_string(WEB_TYPE_TEXT_BYTES)),
            ("submit", boolean()),
        ]),
        &["paneId", "ref", "text"],
    )
}

pub(super) fn web_press_schema() -> Value {
    object(
        fields(&[
            ("paneId", id()),
            (
                "key",
                json!({"type":"string","minLength":1,"maxLength":WEB_KEY_CHARS}),
            ),
        ]),
        &["paneId", "key"],
    )
}

pub(super) fn web_select_schema() -> Value {
    object(
        fields(&[
            ("paneId", id()),
            ("ref", id()),
            (
                "value",
                bounded_string(soyeht_protocol::limits::WEB_FIELD_BYTES),
            ),
        ]),
        &["paneId", "ref", "value"],
    )
}

pub(super) fn web_scroll_schema() -> Value {
    object(
        fields(&[
            ("paneId", id()),
            ("ref", id()),
            (
                "dx",
                integer(-(WEB_SCROLL_DELTA as i64), WEB_SCROLL_DELTA as i64),
            ),
            (
                "dy",
                integer(-(WEB_SCROLL_DELTA as i64), WEB_SCROLL_DELTA as i64),
            ),
        ]),
        &["paneId", "dx", "dy"],
    )
}

pub(super) fn web_wait_schema() -> Value {
    object(
        fields(&[
            ("paneId", id()),
            (
                "text",
                bounded_string(soyeht_protocol::limits::WEB_FIELD_BYTES),
            ),
            (
                "selector",
                bounded_string(soyeht_protocol::limits::WEB_FIELD_BYTES),
            ),
            ("networkIdle", boolean()),
            (
                "timeoutMs",
                integer(0, soyeht_protocol::limits::WEB_WAIT_TIMEOUT_MS as i64),
            ),
        ]),
        &["paneId", "timeoutMs"],
    )
}

pub(super) fn web_evaluate_schema() -> Value {
    object(
        fields(&[
            ("paneId", id()),
            (
                "js",
                bounded_string(soyeht_protocol::limits::WEB_EVALUATE_BYTES),
            ),
        ]),
        &["paneId", "js"],
    )
}

pub(super) fn web_screenshot_schema() -> Value {
    object(
        fields(&[("paneId", id()), ("fullPage", boolean())]),
        &["paneId"],
    )
}

pub(super) fn web_read_schema() -> Value {
    object(
        fields(&[
            ("paneId", id()),
            (
                "screens",
                integer(1, soyeht_protocol::limits::WEB_READ_SCREENS as i64),
            ),
        ]),
        &["paneId"],
    )
}

pub(super) fn web_since_schema() -> Value {
    object(
        fields(&[("paneId", id()), ("since", decimal())]),
        &["paneId"],
    )
}

/// One side of a web pane's viewport, in pixels.
fn extent() -> Value {
    integer(1, soyeht_protocol::limits::WEB_EXTENT_MAX as i64)
}

pub(super) fn web_resize_schema() -> Value {
    object(
        fields(&[
            ("paneId", id()),
            (
                "preset",
                json!({"type":"string","enum":["iphone_se","iphone_15_pro","ipad","responsive"]}),
            ),
            ("width", extent()),
            ("height", extent()),
            ("rotate", boolean()),
        ]),
        &["paneId"],
    )
}
