use super::*;
use crate::web::test_support::{connect_local, create_web_pane, next_json, request, temp_root};
use crate::{dispatch::Outcome, outbox, ports::testing::FixedClock};
use serde_json::json;
use soyeht_protocol::frame::Frame;
use std::sync::Arc;

fn command_params(pane_id: &str, key: &str) -> WebCommandParams {
    serde_json::from_value(json!({
        "paneId":pane_id,"command":"navigate","args":{"action":"reload"},
        "timeoutMs":100,"operationKey":key
    }))
    .unwrap()
}

fn navigate_params(pane_id: &str, key: &str) -> Value {
    json!({"paneId":pane_id,"action":"reload","idempotencyKey":key})
}

fn human_args(args: Value) -> Value {
    let mut args = args.as_object().unwrap().clone();
    args.insert(
        "_soyehtAccess".into(),
        json!({"session":"human","evaluation":false}),
    );
    Value::Object(args)
}

fn assert_human_args(command: &Value, args: Value) {
    assert_eq!(command["params"]["args"], human_args(args));
}

async fn connect(core: &mut Core, capabilities: Value) -> Client {
    connect_local(core, "web-host-test", capabilities).await
}

type Client = (String, outbox::Receiver);

/// A core and its folder, the connection that hosts its web panes, one that does not, and a web
/// pane that one opened.
async fn hosted_pane() -> ((Core, std::path::PathBuf), Client, Client, String) {
    let root = temp_root();
    let mut core = Core::open(&root).unwrap();
    let host = connect(&mut core, json!(["web_host"])).await;
    let caller = connect(&mut core, json!([])).await;
    let pane = create_web_pane(&mut core, &caller.0, &root);
    ((core, root), host, caller, pane)
}

#[tokio::test]
async fn a_command_the_host_has_not_answered_is_a_deadline_of_the_tick() {
    // A quiet engine whose ceiling is a minute: its first deadline is the skills probe, at 1.7 s.
    let (mut core, root) =
        crate::tick_due::tests::quiet_core_with(Some(std::time::Duration::from_secs(60)));
    let (_host, _host_receiver) = connect(&mut core, json!(["web_host"])).await;
    let (caller, _caller_receiver) = connect(&mut core, json!([])).await;
    let pane = create_web_pane(&mut core, &caller, &root);
    // The requests wrote to the store; the polls rest again on a run of the tick.
    core.poll_output().unwrap();
    let quiet = crate::tick_due::wait(&core);
    assert!(quiet > std::time::Duration::from_millis(100), "{quiet:?}");

    let raw = navigate_params(&pane, "operation");
    let params = command_params(&pane, "operation");
    let now = core.now_ms();
    let id = core
        .queue_web_command(&caller, json!(44), "web.navigate", &raw, params)
        .unwrap();
    assert_eq!(
        core.web_waiters[&id].deadline_ms,
        now + 100 + WAIT_DEADLINE_GRACE_MS
    );
    // Bring the deadline inside the quiet ceiling so `tick_due::wait` reflects it.
    core.web_waiters.get_mut(&id).unwrap().deadline_ms -= WAIT_DEADLINE_GRACE_MS;
    assert_eq!(
        crate::tick_due::wait(&core),
        std::time::Duration::from_millis(100)
    );
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn the_command_and_the_caller_past_the_contracts_waiters_are_refused() {
    let ((mut core, root), (_host, _host_receiver), (caller, _caller_receiver), pane) =
        hosted_pane().await;
    let queue = |core: &mut Core, request: usize, key: &str| {
        core.queue_web_command(
            &caller,
            json!(request),
            "web.navigate",
            &navigate_params(&pane, key),
            command_params(&pane, key),
        )
    };
    let waiters = soyeht_protocol::limits::WEB_COMMAND_WAITERS;
    assert_eq!(waiters, 64);
    for command in 0..waiters {
        queue(&mut core, command, &format!("operation-{command}")).unwrap();
    }
    let refused = queue(&mut core, waiters, "one-more").unwrap_err();
    assert_eq!(errors::kind(&refused), ErrorKind::PaneBusy);
    assert_eq!(core.web_waiters.len(), waiters);
    // An agent command that would ask for permission saves and publishes nothing when full.
    core.panes.get_mut(&pane).unwrap().stored.pane.url = Some("https://example.test/".into());
    let (agent, _agent_receiver) = connect(&mut core, json!([])).await;
    crate::web::test_support::bind_agent(&mut core, &agent, &pane, &root);
    let (viewer, mut viewer_receiver) = connect(&mut core, json!([])).await;
    core.clients.get_mut(&viewer).unwrap().events = true;
    let eval = request(
        3 * waiters as u64,
        "web.evaluate",
        json!({"paneId":pane,"js":"1+1","idempotencyKey":"eval-full"}),
    );
    let refused = core.dispatch(&agent, eval).err().unwrap();
    assert_eq!(errors::kind(&refused), ErrorKind::PaneBusy);
    assert!(core.store.open_web_permissions().unwrap().is_empty());
    let events = core.store.replay(0).unwrap().1;
    assert!(
        events
            .iter()
            .all(|ev| ev.method != event::PANE_PERMISSION_REQUESTED)
    );
    let waited = std::time::Duration::from_millis(30);
    assert!(
        tokio::time::timeout(waited, viewer_receiver.next())
            .await
            .is_err()
    );
    // The callers that wait for one command have the same cap. The first of them queued it.
    for caller_request in 1..waiters {
        queue(&mut core, waiters + caller_request, "operation-0").unwrap();
    }
    let refused = queue(&mut core, 2 * waiters, "operation-0").unwrap_err();
    assert_eq!(errors::kind(&refused), ErrorKind::PaneBusy);
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn one_local_host_routes_typed_bounded_results_and_disconnects_fail_waiters() {
    let root = temp_root();
    let mut core = Core::open(&root).unwrap();
    core.clock = Arc::new(FixedClock(10));
    let (host, mut host_receiver) = connect(&mut core, json!(["web_host"])).await;
    let (caller, mut caller_receiver) = connect(&mut core, json!([])).await;
    let pane = create_web_pane(&mut core, &caller, &root);
    let raw = navigate_params(&pane, "operation");
    let params = command_params(&pane, "operation");
    let command_id = core
        .queue_web_command(&caller, json!(44), "web.navigate", &raw, params.clone())
        .unwrap();
    let repeated_id = core
        .queue_web_command(&caller, json!(440), "web.navigate", &raw, params)
        .unwrap();
    assert_eq!(repeated_id, command_id);
    let command = next_json(&mut host_receiver).await;
    assert_eq!(command["id"], command_id);
    assert_eq!(command["method"], "web.command");
    assert_eq!(command["params"]["paneId"], pane);
    assert!(
        core.web_host_response(
            &host,
            json!({"jsonrpc":"2.0","id":command_id,"result":{"paneId":"wrong"}}),
        )
        .is_err()
    );
    core.web_host_response(
        &host,
        json!({"jsonrpc":"2.0","id":command_id,"result":{"paneId":pane,"value":[]}}),
    )
    .unwrap();
    let response = next_json(&mut caller_receiver).await;
    assert_eq!(response["id"], 44);
    assert_eq!(response["result"], json!({"paneId":pane,"accepted":true}));
    let repeated = next_json(&mut caller_receiver).await;
    assert_eq!(repeated["id"], 440);
    assert_eq!(repeated["result"], response["result"]);
    let Outcome::Reply(stored) = core
        .dispatch(
            &caller,
            request(441, "web.navigate", navigate_params(&pane, "operation")),
        )
        .unwrap()
    else {
        panic!("stored web navigation should reply immediately")
    };
    assert_eq!(stored, response["result"]);
    // An answer to a command the engine no longer waits for is late, and is ignored.
    let late = json!({"jsonrpc":"2.0","id":command_id,"error":{"code":-32603,"message":"late"}});
    core.web_host_response(&host, late).unwrap();

    let raw = navigate_params(&pane, "timeout");
    core.queue_web_command(
        &caller,
        json!(45),
        "web.navigate",
        &raw,
        command_params(&pane, "timeout"),
    )
    .unwrap();
    let _ = next_json(&mut host_receiver).await;
    core.clock = Arc::new(FixedClock(10 + 100 + WAIT_DEADLINE_GRACE_MS));
    core.advance_web_commands().unwrap();
    let timeout = next_json(&mut caller_receiver).await;
    assert_eq!(timeout["id"], 45);
    assert_eq!(timeout["error"]["data"]["kind"], "web_host_unavailable");

    core.clock = Arc::new(FixedClock(200));
    let raw = navigate_params(&pane, "disconnect");
    core.queue_web_command(
        &caller,
        json!(46),
        "web.navigate",
        &raw,
        command_params(&pane, "disconnect"),
    )
    .unwrap();
    let _ = next_json(&mut host_receiver).await;
    core.disconnect_web_host(&host).unwrap();
    let disconnected = next_json(&mut caller_receiver).await;
    assert_eq!(disconnected["id"], 46);
    assert_eq!(
        disconnected["error"]["data"]["kind"],
        "web_host_unavailable"
    );
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn web_wait_gives_the_host_grace_past_timeout_ms_to_answer_unmatched() {
    let ((mut core, root), (host, mut host_rx), (caller, mut caller_rx), pane) =
        hosted_pane().await;
    core.clock = Arc::new(FixedClock(1_000));
    let wait = json!({"paneId":pane,"text":"ready","timeoutMs":100});
    assert!(matches!(
        core.dispatch(&caller, request(50, "web.wait", wait.clone())),
        Ok(Outcome::Queued)
    ));
    let command = next_json(&mut host_rx).await;
    // At timeoutMs the host has just finished waiting and still answers matched: false.
    core.clock = Arc::new(FixedClock(1_100));
    core.advance_web_commands().unwrap();
    core.web_host_response(
        &host,
        json!({"jsonrpc":"2.0","id":command["id"],"result":{
            "paneId":pane,"value":{"matched":false}}}),
    )
    .unwrap();
    let answered = next_json(&mut caller_rx).await;
    assert_eq!(answered["id"], 50);
    assert_eq!(answered["result"], json!({"paneId":pane,"matched":false}));

    // A silent host still times out once the grace window has elapsed.
    assert!(matches!(
        core.dispatch(&caller, request(51, "web.wait", wait)),
        Ok(Outcome::Queued)
    ));
    let _ = next_json(&mut host_rx).await;
    core.clock = Arc::new(FixedClock(1_100 + 100 + WAIT_DEADLINE_GRACE_MS));
    core.advance_web_commands().unwrap();
    let failed = next_json(&mut caller_rx).await;
    assert_eq!(failed["id"], 51);
    assert_eq!(failed["error"]["data"]["kind"], "web_host_unavailable");
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn a_second_live_host_and_nonlocal_host_claims_are_rejected() {
    let root = temp_root();
    let mut core = Core::open(&root).unwrap();
    let (_host, _host_receiver) = connect(&mut core, json!(["web_host"])).await;
    let (sender, mut receiver) = outbox::channel();
    let second = core.connect(true, false, sender).unwrap();
    let _ = next_json(&mut receiver).await;
    let duplicate = core.dispatch(
        &second,
        request(
            1,
            "hello",
            json!({"client":"second","clientVersion":"1","protocolVersion":1,
                "capabilities":["web_host"]}),
        ),
    );
    let Err(duplicate) = duplicate else {
        panic!("second web host should be rejected")
    };
    assert_eq!(errors::kind(&duplicate), ErrorKind::WebHostUnavailable);
    let (sender, mut receiver) = outbox::channel();
    let remote = core.connect(false, false, sender).unwrap();
    let _ = next_json(&mut receiver).await;
    let rejected = core.dispatch(
        &remote,
        request(
            1,
            "hello",
            json!({"client":"remote","clientVersion":"1","protocolVersion":1,
                "deviceToken":"unused","capabilities":["web_host"]}),
        ),
    );
    let Err(rejected) = rejected else {
        panic!("remote web host should be rejected")
    };
    assert_eq!(errors::kind(&rejected), ErrorKind::Unauthorized);
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn reads_are_fresh_and_mutations_are_typed_bounded_and_idempotent() {
    let ((mut core, root), (host, mut host_receiver), (caller, mut caller_receiver), pane) =
        hosted_pane().await;
    let Outcome::Queued = core
        .dispatch(
            &caller,
            request(4, "web.snapshot", json!({"paneId":pane,"screenshot":true})),
        )
        .unwrap()
    else {
        panic!("snapshot should wait for the host")
    };
    let snapshot_command = next_json(&mut host_receiver).await;
    assert_eq!(snapshot_command["params"]["command"], "snapshot");
    assert_human_args(&snapshot_command, json!({"screenshot":true}));
    assert!(snapshot_command["params"]["operationKey"].is_string());
    let oversized = "x".repeat(soyeht_protocol::limits::WEB_SNAPSHOT_BYTES);
    assert!(
        core.web_host_response(
            &host,
            json!({"jsonrpc":"2.0","id":snapshot_command["id"],"result":{
                "paneId":pane,"value":{"navigationGeneration":"1","title":"Page",
                    "url":"https://example.test/","nodes":[],"truncated":false,
                    "unknown":oversized}}}),
        )
        .is_err()
    );
    assert!(
        core.web_host_response(
            &host,
            json!({"jsonrpc":"2.0","id":snapshot_command["id"],"result":{
                "paneId":pane,"value":{"navigationGeneration":"1","title":"Page",
                    "url":"https://example.test/","truncated":false}}}),
        )
        .is_err()
    );
    core.web_host_response(
        &host,
        json!({"jsonrpc":"2.0","id":snapshot_command["id"],"result":{
            "paneId":pane,"value":{"navigationGeneration":"1","title":"Page",
                "url":"https://example.test/","nodes":[],"truncated":false}}}),
    )
    .unwrap();
    let snapshot = next_json(&mut caller_receiver).await;
    assert_eq!(snapshot["result"]["title"], "Page");
    assert_eq!(snapshot["result"]["paneId"], pane);
    assert!(matches!(
        core.dispatch(
            &caller,
            request(5, "web.snapshot", json!({"paneId":pane,"screenshot":true})),
        )
        .unwrap(),
        Outcome::Queued
    ));
    let fresh_snapshot = next_json(&mut host_receiver).await;
    assert_ne!(fresh_snapshot["id"], snapshot_command["id"]);
    core.web_host_response(
        &host,
        json!({"jsonrpc":"2.0","id":fresh_snapshot["id"],"result":{
            "paneId":pane,"value":{"navigationGeneration":"1","title":"Page 2",
                "url":"https://example.test/","nodes":[],"truncated":false}}}),
    )
    .unwrap();
    let _ = next_json(&mut caller_receiver).await;
    let click = json!({"paneId":pane,"ref":"e1","idempotencyKey":"click-1"});
    assert!(matches!(
        core.dispatch(&caller, request(6, "web.click", click.clone()))
            .unwrap(),
        Outcome::Queued
    ));
    let click_command = next_json(&mut host_receiver).await;
    assert_human_args(&click_command, json!({"ref":"e1"}));
    core.web_host_response(
        &host,
        json!({"jsonrpc":"2.0","id":click_command["id"],"result":{
            "paneId":pane,"value":{"completed":true}}}),
    )
    .unwrap();
    let clicked = next_json(&mut caller_receiver).await;
    assert_eq!(clicked["result"], json!({"paneId":pane,"completed":true}));
    let Outcome::Reply(repeated) = core
        .dispatch(&caller, request(7, "web.click", click))
        .unwrap()
    else {
        panic!("completed mutation should use its durable receipt")
    };
    assert_eq!(repeated, clicked["result"]);
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn screenshot_bytes_commit_exactly_and_precede_the_json_response() {
    let response = image_precedes_response(
        "web.screenshot",
        |reference| json!({"image":reference,"endOfPage":false}),
    )
    .await;
    assert_eq!(response["result"]["image"]["name"], "screenshot.png");
    assert_eq!(response["result"]["endOfPage"], false);
}

#[tokio::test]
async fn read_returns_its_text_and_links_after_the_committed_image() {
    let response = image_precedes_response("web.read", |reference| {
        json!({"navigationGeneration":"3","title":"Feed","url":"https://example.test/",
            "screens":2,"text":"First post\nSecond post",
            "links":[{"text":"First","href":"https://example.test/1"}],
            "endOfPage":false,"truncated":false,"image":reference})
    })
    .await;
    assert_eq!(response["result"]["text"], "First post\nSecond post");
    assert_eq!(
        response["result"]["links"][0]["href"],
        "https://example.test/1"
    );
    assert_eq!(response["result"]["screens"], 2);
}

#[tokio::test]
async fn an_image_answer_that_comes_late_does_not_break_the_next_answer() {
    let response =
        image_after_late_answer("web.screenshot", |image| json!({"image":image}), true).await;
    assert_eq!(response["id"], 4);
    assert_eq!(response["result"]["image"]["bytes"], "11");
}

async fn image_precedes_response(method: &str, value: impl Fn(Value) -> Value) -> Value {
    image_after_late_answer(method, value, false).await
}

/// Its connection closes after an answer it still waits for (contract 08): what it sends meanwhile
/// answers no command.
#[tokio::test]
async fn a_host_whose_connection_is_closing_answers_no_command() {
    let ((mut core, root), (host, mut host_receiver), (caller, mut caller_receiver), pane) =
        hosted_pane().await;
    let raw = navigate_params(&pane, "operation");
    let params = command_params(&pane, "operation");
    let command = core
        .queue_web_command(&caller, json!(46), "web.navigate", &raw, params)
        .unwrap();
    assert_eq!(next_json(&mut host_receiver).await["id"], command);
    core.clients[&host].outbox.close_after_answer(
        outbox::CloseReason::DeviceRevoked,
        soyeht_protocol::method::DEVICE_REVOKE,
    );
    let answer = json!({"jsonrpc":"2.0","id":command,"result":{"paneId":pane,"value":[]}});
    let refused = core.web_host_response(&host, answer).unwrap_err();
    assert_eq!(
        errors::kind(&refused),
        soyeht_protocol::ErrorKind::Unauthorized
    );
    assert!(core.web_waiters.contains_key(&command));
    let waited = std::time::Duration::from_millis(30);
    assert!(
        tokio::time::timeout(waited, caller_receiver.next())
            .await
            .is_err()
    );
    crate::test_paths::remove_after(core, root);
}

/// With `late`, the host first answers, with an image, a command the engine had stopped waiting
/// for; the answer that follows must still be accepted.
async fn image_after_late_answer(
    method: &str,
    value: impl Fn(Value) -> Value,
    late: bool,
) -> Value {
    let root = temp_root();
    let mut core = Core::open(&root).unwrap();
    let (host, mut host_receiver) = connect(&mut core, json!(["web_host"])).await;
    let (caller, mut caller_receiver) = connect(&mut core, json!([])).await;
    let pane = create_web_pane(&mut core, &caller, &root);
    if late {
        let Outcome::Queued = core
            .dispatch(&caller, request(5, method, json!({"paneId":pane})))
            .unwrap()
        else {
            panic!("the first command should wait for the host")
        };
        let first = next_json(&mut host_receiver).await;
        core.fail_web_waiter(first["id"].as_str().unwrap(), "Web host command timed out")
            .unwrap();
        assert_eq!(next_json(&mut caller_receiver).await["id"], 5);
        let stale = "ffeeddcc-bbaa-4977-8899-001122334455";
        core.attachment_chunk(
            &host,
            soyeht_protocol::attachment::attachment_header(stale).unwrap(),
            b"late",
        )
        .unwrap();
        core.web_host_response(
            &host,
            json!({"jsonrpc":"2.0","id":first["id"],"result":{"paneId":pane,"value":{"image":{
                "attachmentId":stale,"mimeType":"image/png","name":"screenshot.png","bytes":"4"}}}}),
        )
        .unwrap();
    }
    let Outcome::Queued = core
        .dispatch(&caller, request(4, method, json!({"paneId":pane})))
        .unwrap()
    else {
        panic!("screenshot should wait for the host")
    };
    let command = next_json(&mut host_receiver).await;
    let attachment_id = "00112233-4455-4677-8899-aabbccddeeff";
    let image = b"bounded-png";
    let reference = json!({
        "attachmentId":attachment_id,
        "mimeType":"image/png",
        "name":"screenshot.png",
        "bytes":image.len().to_string()
    });
    core.attachment_chunk(
        &host,
        soyeht_protocol::attachment::attachment_header(attachment_id).unwrap(),
        image,
    )
    .unwrap();
    core.web_host_response(
        &host,
        json!({"jsonrpc":"2.0","id":command["id"],"result":{
            "paneId":pane,"value":value(reference.clone())
        }}),
    )
    .unwrap();

    let Frame::Attachment { header, bytes } = caller_receiver.next().await.unwrap().unwrap().frame
    else {
        panic!("attachment must precede its response")
    };
    assert_eq!(
        header,
        soyeht_protocol::attachment::attachment_header(attachment_id).unwrap()
    );
    assert_eq!(bytes, image);
    let response = next_json(&mut caller_receiver).await;
    assert_eq!(response["id"], 4);
    assert_eq!(response["result"]["image"], reference);

    crate::test_paths::remove_after(core, root);
    response
}
