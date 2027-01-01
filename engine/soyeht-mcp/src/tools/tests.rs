use super::*;
use crate::engine::{EngineAttachment, EngineResponse};
use soyeht_protocol::AttachmentRef;
use std::collections::VecDeque;

struct FakeEngine {
    role: Role,
    calls: VecDeque<(String, Value)>,
    responses: VecDeque<Value>,
}
impl EnginePort for FakeEngine {
    fn role(&self) -> &Role {
        &self.role
    }
    fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.calls.push_back((method.into(), params));
        Ok(self
            .responses
            .pop_front()
            .unwrap_or_else(|| json!({"accepted":true})))
    }
}
fn context(task: bool) -> TaskContext {
    TaskContext {
        workspace_id: "workspace".into(),
        pane_id: "pane".into(),
        session_generation: 7,
        task_id: task.then(|| "WS-1".into()),
        attempt: task.then_some(3),
    }
}

#[test]
fn agent_tools_refuse_other_task_id_accept_own_and_require_a_current_attempt() {
    let mut service = Service::new(agent_engine(), context(true));
    let other = service
        .call("task_comment", json!({"text":"milestone","taskId":"other"}))
        .unwrap_err()
        .to_string();
    assert!(
        other.contains("WS-1") && other.contains("taskId"),
        "{other}"
    );
    assert!(service.engine.calls.is_empty());
    service
        .call("task_comment", json!({"text":"milestone","taskId":"WS-1"}))
        .unwrap();
    let (method, params) = service.engine.calls.pop_front().unwrap();
    assert_eq!(method, method::TASK_COMMENT);
    assert_eq!(params["workspaceId"], "workspace");
    assert_eq!(params["taskId"], "WS-1");
    assert_eq!(params["paneId"], "pane");
    assert_eq!(params["sessionGeneration"], 7);
    assert_eq!(params["attempt"], 3);
    assert!(params["idempotencyKey"].as_str().is_some());
    let unknown = service
        .call("task_comment", json!({"text":"x","attempt":99}))
        .unwrap_err()
        .to_string();
    assert!(
        unknown.contains("`task_comment` has no argument `attempt`"),
        "{unknown}"
    );
    assert!(
        unknown.contains("it takes:") && unknown.contains("text"),
        "{unknown}"
    );

    let mut service = Service::new(agent_engine(), context(false));
    assert!(matches!(
        service.call(
            "task_complete",
            json!({"summary":"done","contractChanges":[],"outOfScopeEdits":[]})
        ),
        Err(Error::TaskContextRequired("task_complete"))
    ));
}

fn engine(role: Role) -> FakeEngine {
    FakeEngine {
        role,
        calls: VecDeque::new(),
        responses: VecDeque::new(),
    }
}

fn agent_engine() -> FakeEngine {
    engine(Role::Agent)
}

fn names(service: &Service<FakeEngine>) -> Vec<String> {
    service.list()["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_terminal_pane_can_look_up_and_message_agents_and_nothing_else() {
    let mut service = Service::terminal(agent_engine());
    assert_eq!(
        names(&service),
        ["list_agents", "message_agent", "message_status"]
    );
    // A held message waits for the person, so whoever sends one is told to say so.
    let listed = service.list();
    for tool in [&listed["tools"][0], &listed["tools"][1]] {
        let text = tool["description"].as_str().unwrap();
        assert!(text.contains("tell the person yourself"), "{text}");
    }
    // Unsaid, a harness takes each for one that destroys, and asks the person before every message.
    let hints = |at: usize| listed["tools"][at]["annotations"].clone();
    assert_eq!(hints(0)["readOnlyHint"], true);
    assert_eq!(hints(1)["destructiveHint"], false);
    assert_eq!(hints(1)["openWorldHint"], false);
    assert_eq!(hints(2)["readOnlyHint"], true);

    service.call("list_agents", json!({})).unwrap();
    service
        .call(
            "message_agent",
            json!({"targetName":"Livia","text":"hello","inReplyTo":"m:F8C1"}),
        )
        .unwrap();
    let (method, params) = service.engine.calls.pop_front().unwrap();
    assert_eq!(method, "agent.list");
    assert_eq!(params, json!({}));
    let (method, params) = service.engine.calls.pop_front().unwrap();
    assert_eq!(method, "agent.message");
    // The pane is the connection's: nothing of a workspace or a pane goes with the message.
    assert_eq!(params["targetName"], "Livia");
    assert!(params["idempotencyKey"].as_str().is_some());
    assert!(params.get("paneId").is_none() && params.get("workspaceId").is_none());

    // Every other tool is refused before it reaches the engine, a task or web tool included.
    for tool in ["task_next", "task_list", "loop_set", "web_open", "web_read"] {
        assert!(
            matches!(service.call(tool, json!({})), Err(Error::ToolForbidden(_))),
            "{tool}"
        );
    }
    assert!(service.engine.calls.is_empty());
}

#[test]
fn a_server_outside_a_soyeht_pane_has_no_tools_and_no_engine() {
    let mut service = Service::outside();
    assert_eq!(service.list(), json!({"tools":[]}));
    for tool in ["list_agents", "message_agent", "task_next"] {
        assert!(matches!(
            service.call(tool, json!({"text":"x","targetName":"y"})),
            Err(Error::ToolForbidden(_))
        ));
    }
}

#[test]
fn peer_tools_use_binding_identity_and_validate_target() {
    let mut service = Service::new(agent_engine(), context(false));
    let listing = service.list();
    let names = listing["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect::<Vec<_>>();
    assert!(names.contains(&"list_agents"));
    assert!(names.contains(&"message_agent"));
    let tool = listing["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "message_agent")
        .unwrap();
    // The reply rule reaches the model in the tool itself, whatever the harness.
    let description = tool["description"].as_str().unwrap();
    assert!(description.contains("[sender → you · m:ID]"));
    assert!(description.contains("targetName") && description.contains("inReplyTo"));
    let properties = &tool["inputSchema"]["properties"];
    assert!(properties["targetName"]["description"].is_string());
    let reply = &properties["inReplyTo"];
    assert!(reply["description"].as_str().unwrap().contains("m:"));
    // The bound of the protocol (`AgentMessageParams.inReplyTo`).
    assert_eq!(reply["maxLength"], 16);
    service.call("list_agents", json!({})).unwrap();
    assert_eq!(service.engine.calls.pop_front().unwrap().0, "agent.list");
    service
        .call(
            "message_agent",
            json!({"targetPaneId":"recipient","text":"hello"}),
        )
        .unwrap();
    let (method, params) = service.engine.calls.pop_front().unwrap();
    assert_eq!(method, "agent.message");
    assert_eq!(params["targetPaneId"], "recipient");
    assert!(params["idempotencyKey"].as_str().is_some());
    assert!(params.get("paneId").is_none());
    assert!(
        service
            .call(
                "message_agent",
                json!({"targetPaneId":"recipient","text":"hello","paneId":"spoof"})
            )
            .is_err()
    );
    service
        .call(
            "message_agent",
            json!({"targetName":"Codex","text":"hello","inReplyTo":"m:F8C1"}),
        )
        .unwrap();
    let (_, params) = service.engine.calls.pop_front().unwrap();
    assert_eq!(params["targetName"], "Codex");
    assert_eq!(params["inReplyTo"], "m:F8C1");
    assert!(params.get("targetPaneId").is_none());
}

#[test]
fn role_lists_are_closed_and_the_lead_cannot_complete() {
    let agent = Service::new(agent_engine(), context(false));
    let chief = Service::new(engine(Role::Chief), context(false));
    let names = |value: Value| {
        value["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let agent_names = names(agent.list());
    let chief_names = names(chief.list());
    assert!(
        TOOLS
            .iter()
            .all(|tool| tool.method != "pane.experiment.hook")
    );
    assert!(agent_names.contains(&"task_next".into()));
    assert!(agent_names.contains(&"task_complete".into()));
    assert!(!agent_names.contains(&"task_dispatch".into()));
    assert!(chief_names.contains(&"task_dispatch".into()));
    assert!(chief_names.contains(&"task_list".into()));
    // Opening a pane is the chief's: an executor has no tool for it.
    assert!(chief_names.contains(&"open_pane".into()));
    assert!(!agent_names.contains(&"open_pane".into()));
    // So is the catalogue it opens from.
    assert!(chief_names.contains(&"list_harnesses".into()));
    assert!(!agent_names.contains(&"list_harnesses".into()));
    assert!(!chief_names.contains(&"task_complete".into()));
    for name in ["writing_structure", "writing_variant_add"] {
        assert!(agent_names.contains(&name.into()));
        assert!(chief_names.contains(&name.into()));
    }
    for name in [
        "web_open",
        "web_navigate",
        "web_snapshot",
        "web_click",
        "web_type",
        "web_press",
        "web_hover",
        "web_select",
        "web_scroll",
        "web_wait",
        "web_evaluate",
        "web_screenshot",
        "web_read",
        "web_console",
        "web_network",
        "web_resize",
        "web_close",
    ] {
        assert!(agent_names.contains(&name.into()));
        assert!(chief_names.contains(&name.into()));
    }
    let agent_tools = agent.list();
    let comment = agent_tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "task_comment")
        .unwrap();
    assert!(comment["inputSchema"]["properties"].get("taskId").is_none());
    let chief_tools = chief.list();
    let update = chief_tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "task_update")
        .unwrap();
    assert!(
        update["inputSchema"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("taskId"))
    );
}

#[test]
fn a_resize_takes_sides_up_to_the_contracts_extent() {
    let properties = &web_resize_schema()["properties"];
    for side in ["width", "height"] {
        assert_eq!(properties[side]["minimum"], 1);
        assert_eq!(properties[side]["maximum"], 16_384);
        assert_eq!(properties[side]["maximum"], limits::WEB_EXTENT_MAX);
    }
}

#[test]
fn every_advertised_tool_builds_protocol_valid_parameters() {
    let mut covered = std::collections::BTreeSet::new();
    let mut agent = Service::new(agent_engine(), context(true));
    assert_valid_tools(
        &mut agent,
        &mut covered,
        &[
            ("list_agents", json!({})),
            (
                "message_agent",
                json!({"targetName":"Livia","text":"Hello"}),
            ),
            ("message_status", json!({"messageId":"m:F8C1"})),
            ("task_next", json!({})),
            ("task_show", json!({})),
            ("task_update", json!({"version":1,"title":"Revised"})),
            ("task_comment", json!({"text":"Milestone"})),
            ("task_subitem_add", json!({"text":"Plan"})),
            ("task_subitem_done", json!({"subitemId":"WS-1-T01"})),
            (
                "task_block",
                json!({"type":"missing_information","reason":"Input required"}),
            ),
            ("task_request_review", json!({})),
            (
                "task_complete",
                json!({"summary":"Done","contractChanges":[],"outOfScopeEdits":[]}),
            ),
            ("task_release", json!({})),
            (
                "loop_set",
                json!({"prompt":"Continue","interval":5,"maxRounds":10,"stopWhen":"round_limit","enabled":true}),
            ),
            (
                "report_problem",
                json!({"kind":"tool_failed","text":"task_complete fails every time"}),
            ),
            (
                "writing_structure",
                json!({"fileId":"file-1","revision":"1"}),
            ),
            (
                "writing_variant_add",
                json!({"fileId":"file-1","lineId":"element-3","baseRevision":"1","text":"Another take."}),
            ),
        ],
    );
    assert_web_tools(&mut agent, &mut covered);
    let web_open = agent
        .engine
        .calls
        .iter()
        .find(|(method, _)| method == "web.open")
        .map(|(_, params)| params)
        .unwrap();
    assert_eq!(web_open["workspaceId"], "workspace");
    assert_calls_match_mutating(&agent.engine.calls);

    let mut chief = Service::new(engine(Role::Chief), context(false));
    assert_chief_tools(&mut chief, &mut covered);
    assert_calls_match_mutating(&chief.engine.calls);

    let all: std::collections::BTreeSet<&str> = TOOLS.iter().map(|tool| tool.name).collect();
    assert_eq!(covered, all);
}

fn assert_chief_tools(
    service: &mut Service<FakeEngine>,
    covered: &mut std::collections::BTreeSet<&'static str>,
) {
    assert_valid_tools(
        service,
        covered,
        &[
            (
                "task_create",
                json!({"title":"Build","mustNotChange":"Existing behavior","executor":{"workspaceDefault":true}}),
            ),
            ("task_show", json!({"taskId":"WS-1"})),
            ("task_list", json!({"limit":20})),
            (
                "task_update",
                json!({"taskId":"WS-1","version":1,"priority":"high"}),
            ),
            (
                "task_comment",
                json!({"taskId":"WS-1","text":"Review this"}),
            ),
            (
                "task_dispatch",
                json!({"taskId":"WS-1","preset":{"workspaceDefault":true}}),
            ),
            ("task_unblock", json!({"taskId":"WS-1"})),
            (
                "loop_set",
                json!({"prompt":"Coordinate","interval":5,"maxRounds":10,"stopWhen":"three_empty","enabled":true}),
            ),
            (
                "open_pane",
                json!({"mode":"agent","harness":"claude-code","permissionMode":"plan"}),
            ),
            ("open_pane", json!({"mode":"editor","path":"README.md"})),
            ("list_harnesses", json!({})),
            ("list_harnesses", json!({"limit":8})),
        ],
    );
}

fn assert_web_tools(
    service: &mut Service<FakeEngine>,
    covered: &mut std::collections::BTreeSet<&'static str>,
) {
    assert_valid_tools(
        service,
        covered,
        &[
            (
                "web_open",
                json!({"url":"localhost:3000","workspaceId":"spoofed"}),
            ),
            ("web_navigate", json!({"paneId":"web","action":"reload"})),
            ("web_snapshot", json!({"paneId":"web","screenshot":true})),
            ("web_click", json!({"paneId":"web","ref":"e1"})),
            (
                "web_type",
                json!({"paneId":"web","ref":"e1","text":"Hello","submit":true}),
            ),
            ("web_press", json!({"paneId":"web","key":"Enter"})),
            ("web_hover", json!({"paneId":"web","ref":"e2"})),
            (
                "web_select",
                json!({"paneId":"web","ref":"e3","value":"one"}),
            ),
            (
                "web_scroll",
                json!({"paneId":"web","ref":"e4","dx":0,"dy":600}),
            ),
            (
                "web_wait",
                json!({"paneId":"web","text":"Ready","timeoutMs":5000}),
            ),
            (
                "web_evaluate",
                json!({"paneId":"web","js":"document.title"}),
            ),
            ("web_screenshot", json!({"paneId":"web","fullPage":false})),
            ("web_read", json!({"paneId":"web","screens":6})),
            ("web_console", json!({"paneId":"web","since":"0"})),
            ("web_network", json!({"paneId":"web","since":"0"})),
            ("web_resize", json!({"paneId":"web","preset":"responsive"})),
            ("web_close", json!({"paneId":"web"})),
        ],
    );
}

fn assert_valid_tools(
    service: &mut Service<FakeEngine>,
    covered: &mut std::collections::BTreeSet<&'static str>,
    cases: &[(&'static str, Value)],
) {
    for (name, arguments) in cases {
        covered.insert(name);
        assert!(
            service.call(name, arguments.clone()).is_ok(),
            "{name} did not produce protocol-valid parameters"
        );
    }
}

fn assert_calls_match_mutating(calls: &VecDeque<(String, Value)>) {
    for (method, params) in calls {
        assert_eq!(
            params.get("idempotencyKey").is_some(),
            mutating(method),
            "{method}: {params}"
        );
        assert!(
            soyeht_protocol::validate::parameters(method, params).is_ok(),
            "{method}: {params}"
        );
    }
}

/// A host that answers with a picture of this many bytes.
struct ImageEngine(usize);

impl EnginePort for ImageEngine {
    fn role(&self) -> &Role {
        &Role::Agent
    }

    fn request(&mut self, _method: &str, _params: Value) -> Result<Value> {
        Err(Error::UnexpectedFrame)
    }

    fn request_with_attachment(&mut self, method: &str, _params: Value) -> Result<EngineResponse> {
        assert!(matches!(method, "web.screenshot" | "web.read"));
        let reference = AttachmentRef {
            attachment_id: "00112233-4455-4677-8899-aabbccddeeff".into(),
            mime_type: "image/png".into(),
            name: "screenshot.png".into(),
            bytes: self.0.to_string(),
        };
        Ok(EngineResponse {
            value: json!({"paneId":"web","image":reference}),
            attachment: Some(EngineAttachment {
                reference,
                bytes: b"png".repeat(self.0 / 3 + 1)[..self.0].to_vec(),
            }),
        })
    }
}

#[test]
fn a_picture_over_the_limit_is_left_out_and_the_agent_is_told() {
    let mut service = Service::new(
        ImageEngine(limits::WEB_AGENT_IMAGE_BYTES + 1),
        context(false),
    );
    let mut note = |tool, args| {
        let out = service.call(tool, args).unwrap();
        assert_eq!(out["content"].as_array().unwrap().len(), 2);
        assert_eq!(out["content"][1]["type"], "text");
        out["content"][1]["text"].as_str().unwrap().to_owned()
    };
    let read = note("web_read", json!({"paneId":"web","screens":3}));
    let shot = note("web_screenshot", json!({"paneId":"web"}));
    assert!(read.contains("left out") && read.contains("text and links"));
    let parts = ["left out", "web_snapshot", "web_read", "fullPage: false"];
    assert!(!shot.contains("text and links") && parts.iter().all(|part| shot.contains(part)));
}

#[test]
fn screenshot_tool_returns_mcp_image_content_and_structured_reference() {
    let mut service = Service::new(ImageEngine(3), context(false));
    let result = service
        .call("web_screenshot", json!({"paneId":"web"}))
        .unwrap();
    assert_eq!(result["content"][1]["type"], "image");
    assert_eq!(result["content"][1]["mimeType"], "image/png");
    assert_eq!(result["content"][1]["data"], "cG5n");
    assert_eq!(result["structuredContent"]["image"]["bytes"], "3");
}

#[test]
fn read_tool_bounds_its_screens_and_returns_the_image_with_the_page_text() {
    let mut service = Service::new(ImageEngine(3), context(false));
    let result = service
        .call("web_read", json!({"paneId":"web","screens":3}))
        .unwrap();
    assert_eq!(result["content"][1]["type"], "image");
    assert_eq!(result["structuredContent"]["image"]["bytes"], "3");
    let over = soyeht_protocol::limits::WEB_READ_SCREENS + 1;
    assert!(
        service
            .call("web_read", json!({"paneId":"web","screens":over}))
            .is_err()
    );
    assert!(
        service
            .call("web_read", json!({"paneId":"web","screens":0}))
            .is_err()
    );
}

fn listed(role: Role) -> Vec<Value> {
    let service = Service::new(engine(role), context(true));
    service.list()["tools"].as_array().unwrap().clone()
}

#[test]
fn every_description_gives_its_numbers_and_leaves_no_placeholder() {
    for role in [Role::Agent, Role::Chief] {
        for tool in listed(role) {
            let text = tool["description"].as_str().unwrap();
            assert!(!text.contains(['{', '}']), "{}: {text}", tool["name"]);
            assert!(!text.contains("bounded"), "{}: {text}", tool["name"]);
        }
    }
    let agent = listed(Role::Agent);
    let text = |name: &str| {
        agent.iter().find(|tool| tool["name"] == name).unwrap()["description"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let block = text("task_block");
    assert!(block.contains("after 30 seconds, up to 2 times"), "{block}");
    assert!(text("loop_set").contains("0 means no round limit"));
    assert!(text("web_snapshot").contains("at most 204800 bytes"));
    assert!(text("web_wait").contains("at most 60000 milliseconds"));
}

#[test]
fn executor_and_preset_name_their_fields_and_task_update_takes_the_verification_fields() {
    let chief = listed(Role::Chief);
    let schema =
        |name: &str| chief.iter().find(|tool| tool["name"] == name).unwrap()["inputSchema"].clone();
    let executor = &schema("task_create")["properties"]["executor"];
    let preset = &schema("task_dispatch")["properties"]["preset"];
    for field in [executor, preset] {
        for name in [
            "workspaceDefault",
            "harness",
            "model",
            "effort",
            "permissionMode",
        ] {
            assert!(field["properties"][name].is_object(), "{name}");
        }
    }
    let update = schema("task_update");
    assert!(update["properties"]["howToVerify"].is_object());
    assert!(update["properties"]["mustNotChange"].is_object());
}

#[test]
fn an_executor_is_not_offered_how_its_task_is_verified_and_cannot_send_it() {
    let agent = listed(Role::Agent);
    let update = agent
        .iter()
        .find(|tool| tool["name"] == "task_update")
        .unwrap();
    for name in ["howToVerify", "mustNotChange"] {
        assert!(
            update["inputSchema"]["properties"][name].is_null(),
            "{name}"
        );
    }
    assert!(update["inputSchema"]["properties"]["title"].is_object());
    let mut service = Service::new(agent_engine(), context(true));
    let refused = service
        .call(
            "task_update",
            json!({"version":1,"mustNotChange":"Nothing"}),
        )
        .unwrap_err()
        .to_string();
    assert!(refused.contains("from the chief only"), "{refused}");
    let unknown = service
        .call("task_update", json!({"version":1,"name":"New"}))
        .unwrap_err()
        .to_string();
    for hidden in ["howToVerify", "mustNotChange", "taskId"] {
        assert!(!unknown.contains(hidden), "{unknown}");
    }
    assert!(
        unknown.contains("title") && unknown.contains("version"),
        "{unknown}"
    );
    assert!(
        service
            .call("task_update", json!({"version":1,"title":"Revised"}))
            .is_ok()
    );
}

#[test]
fn a_call_that_cannot_be_made_says_which_part_of_it_is_wrong() {
    let mut service = Service::new(agent_engine(), context(true));
    let cause = |service: &mut Service<FakeEngine>, tool: &str, arguments: Value| {
        service.call(tool, arguments).unwrap_err().to_string()
    };
    assert!(
        cause(&mut service, "no_such_tool", json!({})).contains("no tool is named `no_such_tool`")
    );
    assert!(cause(&mut service, "task_dispatch", json!({})).contains("not offered to this pane"));
    let missing = cause(&mut service, "task_block", json!({"reason":"x"}));
    assert!(
        missing.contains("`task_block` needs the argument type"),
        "{missing}"
    );
    let shape = cause(
        &mut service,
        "task_block",
        json!({"type":"missing_information","reason":1}),
    );
    assert!(
        shape.contains("do not match its schema") && shape.contains("`reason`"),
        "{shape}"
    );
    let range = cause(
        &mut service,
        "web_read",
        json!({"paneId":"web","screens":0}),
    );
    assert!(range.contains("`screens`"), "{range}");
    let pane = cause(&mut service, "web_navigate", json!({"action":"reload"}));
    assert!(pane.contains("needs the argument paneId"), "{pane}");
    let mut chief = Service::new(engine(Role::Chief), context(false));
    let task = cause(&mut chief, "task_show", json!({}));
    assert!(task.contains("needs the argument taskId"), "{task}");
    assert!(cause(&mut service, "task_comment", json!([])).contains("one object"));
    let mut none = Service::new(agent_engine(), context(false));
    let without = cause(&mut none, "task_request_review", json!({}));
    assert!(without.contains("the pane has none"), "{without}");
}

#[test]
fn the_review_tools_say_what_comes_next_and_which_labels_a_declaration_may_carry() {
    let service = Service::new(agent_engine(), context(true));
    let listed = service.list();
    let tool = |name: &str| {
        listed["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap()
            .clone()
    };
    assert!(
        tool("task_request_review")["description"]
            .as_str()
            .unwrap()
            .contains("call task_complete next")
    );
    assert!(
        tool("task_complete")["description"]
            .as_str()
            .unwrap()
            .contains("after task_request_review")
    );
    let label = &tool("task_complete")["inputSchema"]["properties"]["contractChanges"]["items"]["properties"]
        ["label"];
    assert_eq!(
        label["enum"],
        json!([
            "input_gating",
            "silent_fallback",
            "error_handling",
            "return_shape",
            "external_effects"
        ])
    );
}

#[test]
fn task_next_updates_task_context_and_release_or_complete_clears_it() {
    let claim = |id, attempt| {
        json!({
            "empty": false,
            "willRestartSession": false,
            "task": {"taskId": id, "currentAttempt": attempt}
        })
    };
    let mut mock = agent_engine();
    mock.responses = VecDeque::from([
        json!({"empty":true,"willRestartSession":false}),
        claim("WS-2", 1),
        json!({"task":{"taskId":"WS-2"}}),
        json!({"task":{"taskId":"WS-2","currentAttempt":1,"state":"in_progress"}}),
        json!({"task":{"taskId":"WS-2"}}),
        json!({"task":{"taskId":"WS-2","currentAttempt":1,"state":"completed"}}),
        claim("WS-3", 2),
        json!({"task":{"taskId":"WS-3"}}),
        json!({"task":{"taskId":"WS-3","currentAttempt":2,"state":"todo"}}),
    ]);
    let no_task = |service: &mut Service<FakeEngine>| {
        assert!(matches!(
            service.call("task_show", json!({})),
            Err(Error::TaskContextRequired("task_show"))
        ));
    };
    let shows = |service: &mut Service<FakeEngine>, task: &str, attempt: u32| {
        service.call("task_show", json!({})).unwrap();
        let (_, show) = service.engine.calls.back().unwrap();
        assert_eq!(
            (&show["taskId"], &show["attempt"]),
            (&json!(task), &json!(attempt))
        );
    };
    let mut service = Service::new(mock, context(false));
    service.call("task_next", json!({})).unwrap();
    no_task(&mut service);

    service.call("task_next", json!({})).unwrap();
    shows(&mut service, "WS-2", 1);

    let done = json!({"summary":"Done","contractChanges":[],"outOfScopeEdits":[]});
    service.call("task_complete", done.clone()).unwrap();
    service.call("task_show", json!({})).unwrap();
    service.call("task_complete", done).unwrap();
    no_task(&mut service);

    service.call("task_next", json!({})).unwrap();
    shows(&mut service, "WS-3", 2);
    service.call("task_release", json!({})).unwrap();
    no_task(&mut service);
}
