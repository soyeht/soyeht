use super::{
    tests::{
        answer_permission, click, host_answers, is_silent, open_eval_request, open_request,
        opened_pane, probe_click_session, queued, setup, signed_in,
    },
    *,
};
use crate::ports::testing::FixedClock;
use crate::web::test_support::{bind_agent, connect_local, next_json, reply, request};
use serde_json::json;
use soyeht_protocol::{ErrorKind, limits};
use std::sync::Arc;

#[tokio::test]
async fn allow_once_page_code_does_not_authorize_another_caller_or_script() {
    let (mut core, host, mut host_rx, caller, mut caller_rx, pane, root) = setup().await;
    let raw = json!({"paneId":pane,"js":"1+1","idempotencyKey":"shared-key"});
    queued(&mut core, &caller, request(10, method::WEB_EVALUATE, raw));
    let first = open_eval_request(&core, &pane);
    answer_permission(&mut core, &host, &pane, &first.request_id, "allow", "a1");
    let cmd = next_json(&mut host_rx).await;
    host_answers(&mut core, &host, &cmd, json!({"value":"2"}));
    assert_eq!(next_json(&mut caller_rx).await["result"]["value"], "2");

    // Another agent reusing the same idempotencyKey with different JS must be asked anew.
    let (other, _other_rx) = connect_local(&mut core, "other-agent", json!([])).await;
    bind_agent(&mut core, &other, &pane, &root);
    let evil = json!({"paneId":pane,"js":"alert(1)","idempotencyKey":"shared-key"});
    queued(&mut core, &other, request(11, method::WEB_EVALUATE, evil));
    assert!(is_silent(&mut host_rx).await);
    let second = open_eval_request(&core, &pane);
    assert_ne!(second.request_id, first.request_id);
    assert_eq!(
        second.public.presentation.unwrap().command.as_deref(),
        Some("alert(1)")
    );
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn evaluate_permission_shows_the_whole_code() {
    let (mut core, _host, _host_rx, caller, _caller_rx, pane, root) = setup().await;
    let long = "x".repeat(limits::WEB_EVALUATE_BYTES);
    let raw = json!({"paneId":pane,"js":long,"idempotencyKey":"long-js"});
    queued(&mut core, &caller, request(12, method::WEB_EVALUATE, raw));
    let pending = open_eval_request(&core, &pane);
    assert_eq!(pending.public.title, "Run page code?");
    let shown = pending.public.presentation.unwrap();
    assert!(!shown.preview_omitted);
    assert_eq!(shown.command, Some(long));
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn permission_answer_fails_when_pane_moved_to_another_site_and_keeps_grant_scoped() {
    let (mut core, host, mut host_rx, caller, mut caller_rx, pane, root) = setup().await;
    probe_click_session(
        &mut core,
        &host,
        &mut host_rx,
        &caller,
        &pane,
        20,
        "site-change",
    )
    .await;
    let pending = core.store.open_web_permissions().unwrap().pop().unwrap();
    // Pane navigates to another site before the person answers.
    reply(
        &mut core,
        &host,
        request(
            21,
            method::WEB_HOST_NAVIGATED,
            json!({"paneId":pane,"navigationGeneration":"2","url":"https://other.test/",
                "title":"Other","idempotencyKey":"nav-other"}),
        ),
    );
    answer_permission(
        &mut core,
        &host,
        &pane,
        &pending.request_id,
        "workspace",
        "a2",
    );
    assert!(is_silent(&mut host_rx).await);
    let failed = next_json(&mut caller_rx).await;
    assert_eq!(failed["error"]["data"]["kind"], "stale_reference");
    assert_eq!(
        core.panes[&pane].stored.pane.web_session,
        Some(WebSessionState::Anonymous)
    );
    let ws = core.panes[&pane].stored.pane.workspace_id.clone();
    assert!(
        core.store
            .web_session_grant(&ws, "example.test", None)
            .unwrap()
            .is_some()
    );
    assert!(
        core.store
            .web_session_grant(&ws, "other.test", None)
            .unwrap()
            .is_none()
    );
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn a_site_allowed_while_a_call_asks_the_page_is_not_asked_about_again() {
    let (mut core, host, mut host_rx, caller, _caller_rx, pane, root) = setup().await;
    let (raw, params) = click(&pane, "late-grant");
    let id = core
        .queue_web_command(&caller, json!(30), method::WEB_CLICK, &raw, params)
        .unwrap();
    let _ = next_json(&mut host_rx).await;
    let workspace_id = core.panes[&pane].stored.pane.workspace_id.clone();
    StorePort::mutate(&mut core.store, "engine", "seed-grant", "seed", |change| {
        change.save_web_session_grant(&WebSessionGrant {
            workspace_id,
            domain: "example.test".into(),
            scope: WebSessionGrantScope::Workspace,
            granted_by: "mac".into(),
            created_ms: 1_000,
        })?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    signed_in(&mut core, &host, &json!(id), &pane);
    assert!(core.store.open_web_permissions().unwrap().is_empty());
    let sent = next_json(&mut host_rx).await;
    assert_eq!(
        sent["params"]["args"][INTERNAL_ACCESS_KEY]["session"],
        "granted"
    );
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn resuming_after_permission_resets_waiter_deadline_to_command_timeout() {
    let (mut core, host, mut host_rx, caller, mut caller_rx, pane, root) = setup().await;
    let raw = json!({"paneId":pane,"js":"1","idempotencyKey":"dl"});
    queued(&mut core, &caller, request(40, method::WEB_EVALUATE, raw));
    let pending = open_eval_request(&core, &pane);
    // Answer 500 ms before permission expiry: command must still get its full 30 s timeout.
    let answered_at = 1_000 + QUESTION_TIMEOUT_MS - 500;
    core.clock = Arc::new(FixedClock(answered_at));
    answer_permission(&mut core, &host, &pane, &pending.request_id, "allow", "a4");
    let _ = next_json(&mut host_rx).await;
    let deadline = answered_at + 30_000 + crate::web::host::WAIT_DEADLINE_GRACE_MS;
    core.clock = Arc::new(FixedClock(deadline - 1));
    core.advance_web_commands().unwrap();
    assert!(is_silent(&mut caller_rx).await);
    core.clock = Arc::new(FixedClock(deadline));
    core.advance_web_commands().unwrap();
    assert_eq!(
        next_json(&mut caller_rx).await["error"]["data"]["kind"],
        "web_host_unavailable"
    );
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn resuming_web_wait_after_permission_keeps_its_grace_window() {
    let (mut core, host, mut host_rx, caller, mut caller_rx, pane, root) = setup().await;
    let wait = json!({"paneId":pane,"text":"ready","timeoutMs":100});
    queued(&mut core, &caller, request(41, method::WEB_WAIT, wait));
    let probe = next_json(&mut host_rx).await;
    signed_in(&mut core, &host, &probe["id"], &pane);
    let pending = core.store.open_web_permissions().unwrap().pop().unwrap();
    let answered_at = 2_000;
    core.clock = Arc::new(FixedClock(answered_at));
    answer_permission(
        &mut core,
        &host,
        &pane,
        &pending.request_id,
        "workspace",
        "wait-grant",
    );
    let resumed = next_json(&mut host_rx).await;
    core.clock = Arc::new(FixedClock(answered_at + 100));
    core.advance_web_commands().unwrap();
    host_answers(&mut core, &host, &resumed, json!({"matched":false}));
    let reply = next_json(&mut caller_rx).await;
    assert_eq!(reply["id"], 41);
    assert_eq!(reply["result"], json!({"paneId":pane,"matched":false}));
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn a_new_pane_shows_the_grant_of_its_site() {
    let (mut core, host, _host_rx, _caller, _caller_rx, known, root) = setup().await;
    let ws = core.panes[&known].stored.pane.workspace_id.clone();
    // A pane opened directly on a site with a workspace grant starts Granted;
    //    incognito and project pages stay Incognito and Anonymous.
    StorePort::mutate(&mut core.store, "engine", "ws-grant", "seed", |change| {
        for domain in ["example.test", "127.0.0.1"] {
            change.save_web_session_grant(&WebSessionGrant {
                workspace_id: ws.clone(),
                domain: domain.into(),
                scope: WebSessionGrantScope::Workspace,
                granted_by: "mac".into(),
                created_ms: 1_000,
            })?;
        }
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    std::fs::write(root.join("index.html"), "ok").unwrap();
    for (id, mut params, expected) in [
        (
            73,
            json!({"url":"https://example.test/home","newPane":true}),
            WebSessionState::Granted,
        ),
        (
            74,
            json!({"url":"https://example.test/incog","incognito":true,"newPane":true}),
            WebSessionState::Incognito,
        ),
        (75, json!({"path":"index.html"}), WebSessionState::Anonymous),
    ] {
        params["workspaceId"] = json!(ws);
        params["idempotencyKey"] = json!(format!("open-{id}"));
        let pane_id = reply(&mut core, &host, request(id, method::WEB_OPEN, params))["paneId"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(core.panes[&pane_id].stored.pane.web_session, Some(expected));
    }
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn restart_expires_orphaned_web_permissions_and_keeps_the_panes() {
    let (mut core, host, mut host_rx, caller, _caller_rx, known, root) = setup().await;
    queued(&mut core, &caller, open_request(50, "orphan-open"));
    let pane = opened_pane(&core, &known);
    let probe = next_json(&mut host_rx).await;
    signed_in(&mut core, &host, &probe["id"], &pane);
    assert_eq!(core.store.open_web_permissions().unwrap().len(), 1);
    drop(core);

    let mut restored = Core::open(&root).unwrap();
    assert!(restored.store.open_web_permissions().unwrap().is_empty());
    assert!(!restored.panes[&pane].stored.closed);
    assert!(!restored.panes[&known].stored.closed);
    let events = restored.store.replay(0).unwrap().1;
    assert!(
        events
            .iter()
            .any(|ev| ev.method == event::PANE_PERMISSION_ANSWERED)
    );
    crate::test_paths::remove_after(restored, root);
}

#[tokio::test]
async fn workspace_answer_resolves_other_open_site_questions_and_deny_preserves_grant() {
    let (mut core, host, mut host_rx, caller, mut caller_rx, pane1, root) = setup().await;
    let ws = core.panes[&pane1].stored.pane.workspace_id.clone();
    let pane2 = reply(
        &mut core,
        &host,
        request(
            60,
            method::WEB_OPEN,
            json!({"workspaceId":ws,"url":"https://example.test/two","newPane":true,
                "idempotencyKey":"open-p2"}),
        ),
    )["paneId"]
        .as_str()
        .unwrap()
        .to_owned();
    probe_click_session(&mut core, &host, &mut host_rx, &caller, &pane1, 61, "c1").await;
    probe_click_session(&mut core, &host, &mut host_rx, &caller, &pane2, 62, "c2").await;
    let open = core.store.open_web_permissions().unwrap();
    assert_eq!(open.len(), 2);
    answer_permission(
        &mut core,
        &host,
        &open[0].pane_id,
        &open[0].request_id,
        "workspace",
        "a6",
    );
    assert!(core.store.open_web_permissions().unwrap().is_empty());
    let resumed1 = next_json(&mut host_rx).await;
    let resumed2 = next_json(&mut host_rx).await;
    host_answers(&mut core, &host, &resumed1, json!({"completed":true}));
    host_answers(&mut core, &host, &resumed2, json!({"completed":true}));
    let _ = next_json(&mut caller_rx).await;
    let _ = next_json(&mut caller_rx).await;
    assert_eq!(
        core.panes[&pane2].stored.pane.web_session,
        Some(WebSessionState::Granted)
    );

    // A later deny on another question does not clear Granted on a pane whose site is granted.
    let dummy = core
        .new_web_permission(
            &WebPermission {
                agent: true,
                domain: "example.test".into(),
                task_id: None,
                session: SessionAccess::Probe,
                evaluation: false,
                background: false,
                request_id: None,
                expires_ms: None,
            },
            &click(&pane1, "c3").1,
            PermissionRequestKind::WebSession,
        )
        .unwrap();
    core.persist_web_permission(&dummy).unwrap();
    answer_permission(&mut core, &host, &pane1, &dummy.request_id, "deny", "a7");
    assert_eq!(
        core.panes[&pane1].stored.pane.web_session,
        Some(WebSessionState::Granted)
    );
    crate::test_paths::remove_after(core, root);
}

/// An agent that drives one pane, and the host that shows it.
struct Drive {
    core: Core,
    host: String,
    host_rx: crate::outbox::Receiver,
    caller: String,
    caller_rx: crate::outbox::Receiver,
    pane: String,
    asked: u64,
}

impl Drive {
    /// What the host is sent when the agent asks for `method` on the pane.
    async fn ask(&mut self, method: &str, mut params: Value) -> Value {
        self.asked += 1;
        params["paneId"] = json!(self.pane);
        params["idempotencyKey"] = json!(format!("ask-{}", self.asked));
        let asked = request(100 + self.asked, method, params);
        queued(&mut self.core, &self.caller, asked);
        next_json(&mut self.host_rx).await
    }

    async fn scroll(&mut self) -> Value {
        self.ask(method::WEB_SCROLL, json!({"dx":0,"dy":1})).await
    }

    async fn accepts(&mut self, command: &Value) {
        let done = json!({"completed":true});
        host_answers(&mut self.core, &self.host, command, done);
        let _ = next_json(&mut self.caller_rx).await;
    }

    async fn refuses(&mut self, command: &Value, kind: ErrorKind) {
        let error = json!({"code":soyeht_protocol::error_code(&kind),"message":"refused",
            "data":{"kind":kind}});
        let answer = json!({"jsonrpc":"2.0","id":command["id"],"error":error});
        self.core.web_host_response(&self.host, answer).unwrap();
        let _ = next_json(&mut self.caller_rx).await;
    }

    async fn goes_to(&mut self, url: &str) {
        let navigate = self.ask(method::WEB_NAVIGATE, json!({"url":url})).await;
        assert_eq!(site_of(&navigate), Value::Null);
        self.accepts(&navigate).await;
    }

    /// The host reports a page of the pane.
    fn reports(&mut self, generation: u32, url: &str) {
        let page = json!({"paneId":self.pane,"navigationGeneration":generation.to_string(),
            "url":url,"title":url,"idempotencyKey":url});
        let reported = request(99, method::WEB_HOST_NAVIGATED, page);
        reply(&mut self.core, &self.host, reported);
    }

    async fn open_session(&mut self, domain: &str) -> String {
        let cmd = self.scroll().await;
        signed_in(&mut self.core, &self.host, &cmd["id"], &self.pane);
        self.core
            .store
            .open_web_permissions()
            .unwrap()
            .into_iter()
            .find(|item| item.pane_id == self.pane && item.domain == domain)
            .unwrap()
            .request_id
    }

    /// The site of the next command that is not a navigation.
    async fn site(&mut self) -> Value {
        let scroll = self.scroll().await;
        self.accepts(&scroll).await;
        site_of(&scroll)
    }
}

fn site_of(command: &Value) -> Value {
    command["params"]["args"][INTERNAL_ACCESS_KEY]["site"].clone()
}

async fn drive() -> (Drive, std::path::PathBuf) {
    let (core, host, host_rx, caller, caller_rx, pane, root) = setup().await;
    let drive = Drive {
        core,
        host,
        host_rx,
        caller,
        caller_rx,
        pane,
        asked: 0,
    };
    (drive, root)
}

#[tokio::test]
async fn an_agents_command_names_the_site_it_was_decided_for() {
    let (mut drive, root) = drive().await;
    assert_eq!(drive.site().await, "example.test");
    // Page code waits for the person's answer, and is for the site the question named.
    let code = json!({"paneId":drive.pane,"js":"1+1","idempotencyKey":"code"});
    let asked = request(71, method::WEB_EVALUATE, code);
    queued(&mut drive.core, &drive.caller, asked);
    let question = open_eval_request(&drive.core, &drive.pane).request_id;
    let (host, pane) = (drive.host.clone(), drive.pane.clone());
    answer_permission(&mut drive.core, &host, &pane, &question, "allow", "a8");
    let evaluated = next_json(&mut drive.host_rx).await;
    assert_eq!(site_of(&evaluated), "example.test");

    // A person's command and the engine's own reload are for no site.
    let (person, _person_rx) = connect_local(&mut drive.core, "person", json!([])).await;
    let (_, mut clicked) = click(&pane, "a-person");
    let plan = drive
        .core
        .web_permission_plan(&person, method::WEB_CLICK, &clicked);
    plan.unwrap().apply_to(&mut clicked).unwrap();
    assert!(clicked.args[INTERNAL_ACCESS_KEY].get("site").is_none());
    let (_, mut reload) = click(&pane, "the-engine");
    WebPermission::background().apply_to(&mut reload).unwrap();
    assert!(reload.args[INTERNAL_ACCESS_KEY].get("site").is_none());
    crate::test_paths::remove_after(drive.core, root);
}

#[tokio::test]
async fn a_command_is_for_the_site_its_pane_was_sent_to_until_the_host_reports() {
    let (mut drive, root) = drive().await;
    drive.goes_to("https://other.test/page").await;
    assert_eq!(drive.site().await, "other.test");
    // The page before may still report: its navigation is the old one.
    drive.reports(1, "https://example.test/path");
    assert_eq!(drive.site().await, "other.test");
    // The page arrives, at a third site.
    drive.reports(2, "https://third.test/");
    assert_eq!(drive.site().await, "third.test");

    // A report that comes before the answer to the navigation is the newer word.
    let url = json!({"url":"https://late.test/"});
    let late = drive.ask(method::WEB_NAVIGATE, url).await;
    drive.reports(3, "https://arrived.test/");
    drive.accepts(&late).await;
    assert_eq!(drive.site().await, "arrived.test");
    crate::test_paths::remove_after(drive.core, root);
}

#[tokio::test]
async fn a_pane_that_does_not_go_where_it_was_sent_is_where_the_host_last_said() {
    let (mut drive, root) = drive().await;
    let url = json!({"url":"https://signed.test/"});
    let refused = drive.ask(method::WEB_NAVIGATE, url.clone()).await;
    drive.refuses(&refused, ErrorKind::NavigationRefused).await;
    assert_eq!(drive.site().await, "example.test");

    // The person is asked first: the pane goes nowhere until the answer.
    let asked = drive.ask(method::WEB_NAVIGATE, url).await;
    let (host, pane) = (drive.host.clone(), drive.pane.clone());
    signed_in(&mut drive.core, &host, &asked["id"], &pane);
    let here = Some("https://example.test/path");
    assert_eq!(drive.core.current_web_url(&pane).as_deref(), here);
    let open = drive.core.store.open_web_permissions().unwrap();
    let question = &open[0].request_id;
    answer_permission(&mut drive.core, &host, &pane, question, "workspace", "yes");
    let sent = next_json(&mut drive.host_rx).await;
    drive.accepts(&sent).await;
    assert_eq!(drive.site().await, "signed.test");

    // Back names no address.
    let action = json!({"action":"back"});
    let back = drive.ask(method::WEB_NAVIGATE, action).await;
    drive.accepts(&back).await;
    assert_eq!(drive.site().await, "example.test");

    // An element that is gone says nothing of the site; a page of another site does.
    drive.goes_to("https://file.test/").await;
    let element = json!({"ref":"node-1"});
    let clicked = drive.ask(method::WEB_CLICK, element).await;
    drive.refuses(&clicked, ErrorKind::StaleReference).await;
    let seen = drive.scroll().await;
    assert_eq!(site_of(&seen), "file.test");
    drive.refuses(&seen, ErrorKind::StaleReference).await;
    assert_eq!(drive.site().await, "example.test");

    // A host that goes away takes what it was told with it.
    drive.goes_to("https://gone.test/").await;
    drive.core.disconnect(&host).unwrap();
    assert_eq!(drive.core.current_web_url(&pane).as_deref(), here);
    crate::test_paths::remove_after(drive.core, root);
}

#[tokio::test]
async fn closing_web_pane_while_in_use_fails_waiters_clears_driving_and_ends_permissions() {
    let (mut drive, root) = drive().await;
    let (host, pane) = (drive.host.clone(), drive.pane.clone());
    drive.core.clients.get_mut(&host).unwrap().events = true;
    // Start a driving command in flight and a permission-gated evaluate.
    let _cmd = drive.scroll().await;
    let driving_on = next_json(&mut drive.host_rx).await;
    assert_eq!(driving_on["method"], event::WEB_AGENT_DRIVING);
    assert_eq!(driving_on["params"]["on"], true);
    let eval = json!({"paneId": pane, "js": "1+1", "idempotencyKey": "eval-on-close"});
    queued(
        &mut drive.core,
        &drive.caller,
        request(90, method::WEB_EVALUATE, eval),
    );
    assert_eq!(drive.core.store.open_web_permissions().unwrap().len(), 1);
    // Close the web pane while both waiters are live.
    reply(
        &mut drive.core,
        &host,
        request(
            91,
            method::PANE_CLOSE,
            json!({"paneId": pane, "idempotencyKey": "close-web"}),
        ),
    );
    assert!(drive.core.web_waiters.is_empty());
    assert!(drive.core.store.open_web_permissions().unwrap().is_empty());
    let first = next_json(&mut drive.caller_rx).await;
    let second = next_json(&mut drive.caller_rx).await;
    assert!(first.get("error").is_some() && second.get("error").is_some());
    let mut saw_driving_off = false;
    while let Ok(Ok(Some(frame))) =
        tokio::time::timeout(std::time::Duration::from_millis(50), drive.host_rx.next()).await
    {
        if let soyeht_protocol::frame::Frame::Json(text) = frame.frame {
            let msg: Value = serde_json::from_slice(&text).unwrap();
            if msg["method"] == event::WEB_AGENT_DRIVING && msg["params"]["on"] == false {
                saw_driving_off = true;
            }
        }
    }
    assert!(saw_driving_off, "closing pane must clear agent driving");
    crate::test_paths::remove_after(drive.core, root);
}

#[tokio::test]
async fn evaluate_presentation_escapes_controls_without_changing_script_and_bounds_expansion() {
    let (mut core, host, mut host_rx, caller, _caller_rx, pane, root) = setup().await;
    let script = "/*\u{202E}ok*/\u{1B};1+1";
    let raw = json!({"paneId": pane, "js": script, "idempotencyKey": "bidi-js"});
    queued(&mut core, &caller, request(95, method::WEB_EVALUATE, raw));
    let pending = open_eval_request(&core, &pane);
    assert_eq!(
        pending.public.presentation.unwrap().command.as_deref(),
        Some("/*\\u{202E}ok*/\\u{001B};1+1")
    );
    answer_permission(&mut core, &host, &pane, &pending.request_id, "allow", "a9");
    let sent = next_json(&mut host_rx).await;
    assert_eq!(sent["params"]["args"]["js"], script);

    let too_long = format!("{}\u{202E}", "x".repeat(limits::WEB_EVALUATE_BYTES - 4));
    let overflow = json!({"paneId": pane, "js": too_long, "idempotencyKey": "bidi-long"});
    let Err(err) = core.dispatch(&caller, request(96, method::WEB_EVALUATE, overflow)) else {
        panic!("expanded script should be refused");
    };
    assert_eq!(errors::kind(&err), ErrorKind::InvalidParams);
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn disconnected_or_closed_agent_does_not_run_approved_web_permission() {
    let (mut core, host, mut host_rx, caller, _caller_rx, pane, root) = setup().await;
    let eval = json!({"paneId": pane, "js": "1+1", "idempotencyKey": "gone-eval"});
    queued(&mut core, &caller, request(80, method::WEB_EVALUATE, eval));
    let pending = open_eval_request(&core, &pane);
    core.disconnect(&caller).unwrap();
    answer_permission(&mut core, &host, &pane, &pending.request_id, "allow", "a10");
    assert!(core.web_waiters.is_empty());
    assert!(is_silent(&mut host_rx).await);

    // Even if the connection is still present, closing its bound agent pane stops resume.
    let (second, mut second_rx) = connect_local(&mut core, "second-agent", json!([])).await;
    bind_agent(&mut core, &second, &pane, &root);
    queued(&mut core, &second, open_request(82, "gone-open"));
    let opened = opened_pane(&core, &pane);
    let probe = next_json(&mut host_rx).await;
    signed_in(&mut core, &host, &probe["id"], &opened);
    let open_req = core.store.open_web_permissions().unwrap().pop().unwrap();
    core.panes.get_mut("agent-pane").unwrap().stored.closed = true;
    answer_permission(
        &mut core,
        &host,
        &opened,
        &open_req.request_id,
        "workspace",
        "a11",
    );
    assert!(is_silent(&mut host_rx).await);
    assert!(core.panes[&opened].stored.closed);
    assert_eq!(next_json(&mut second_rx).await["id"], 82);
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn remaining_caller_keeps_shared_web_command_when_other_caller_disconnects() {
    let (mut core, host, mut host_rx, caller, _caller_rx, pane, root) = setup().await;
    let (second, mut second_rx) = connect_local(&mut core, "same-agent", json!([])).await;
    let actor = core.clients[&caller].actor.clone();
    let scope = core.clients[&caller].scope.clone();
    let second_client = core.clients.get_mut(&second).unwrap();
    second_client.actor = actor;
    second_client.scope = scope;

    let raw = json!({"paneId": pane, "js": "2+2", "idempotencyKey": "shared-eval"});
    queued(
        &mut core,
        &caller,
        request(85, method::WEB_EVALUATE, raw.clone()),
    );
    queued(&mut core, &second, request(86, method::WEB_EVALUATE, raw));
    let pending = open_eval_request(&core, &pane);
    core.disconnect(&caller).unwrap();
    assert_eq!(core.web_waiters.len(), 1);
    assert_eq!(core.store.open_web_permissions().unwrap().len(), 1);

    answer_permission(&mut core, &host, &pane, &pending.request_id, "allow", "a12");
    let cmd = next_json(&mut host_rx).await;
    host_answers(&mut core, &host, &cmd, json!({"value": "4"}));
    let answered = next_json(&mut second_rx).await;
    assert_eq!(answered["id"], 86);
    assert_eq!(answered["result"]["value"], "4");
    crate::test_paths::remove_after(core, root);
}

#[tokio::test]
async fn resolving_old_session_keeps_permission_required_while_newer_is_open() {
    let (mut drive, root) = drive().await;
    let (host, pane) = (drive.host.clone(), drive.pane.clone());
    let req1 = drive.open_session("example.test").await;

    drive.core.clock = Arc::new(FixedClock(2_000));
    drive.reports(2, "https://other.test/");
    let _req2 = drive.open_session("other.test").await;

    answer_permission(&mut drive.core, &host, &pane, &req1, "deny", "d1");
    assert_eq!(
        drive.core.panes[&pane].stored.pane.web_session,
        Some(WebSessionState::PermissionRequired)
    );

    drive.core.clock = Arc::new(FixedClock(3_000));
    drive.reports(3, "https://third.test/");
    let req3 = drive.open_session("third.test").await;

    drive.core.clock = Arc::new(FixedClock(2_000 + QUESTION_TIMEOUT_MS));
    drive.core.advance_web_permissions().unwrap();
    assert_eq!(
        drive.core.panes[&pane].stored.pane.web_session,
        Some(WebSessionState::PermissionRequired)
    );

    answer_permission(&mut drive.core, &host, &pane, &req3, "deny", "d3");
    assert_eq!(
        drive.core.panes[&pane].stored.pane.web_session,
        Some(WebSessionState::Anonymous)
    );
    crate::test_paths::remove_after(drive.core, root);
}
