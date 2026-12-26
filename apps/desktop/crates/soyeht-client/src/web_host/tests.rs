use super::*;
use serde_json::json;
use soyeht_protocol::WebCommandKind;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

/// A page that answers from a table and remembers what it was asked.
struct FakePage {
    incognito: bool,
    cookies: Result<bool, HostError>,
    generation: AtomicU64,
    bump_on_script: bool,
    bump_on_picture: bool,
    info: Mutex<PageInfo>,
    answers: Vec<(&'static str, String)>,
    asked: Mutex<Vec<String>>,
    navigated: Mutex<Vec<Target>>,
    handoff: Handoff,
}

impl FakePage {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            incognito: false,
            cookies: Ok(false),
            generation: AtomicU64::new(7),
            bump_on_script: false,
            bump_on_picture: false,
            info: Mutex::new(PageInfo {
                url: "https://example.com/".into(),
                title: "Example".into(),
                loading: false,
            }),
            answers: Vec::new(),
            asked: Mutex::new(Vec::new()),
            navigated: Mutex::new(Vec::new()),
            handoff: Handoff::default(),
        })
    }

    fn with(answers: Vec<(&'static str, String)>, cookies: bool, incognito: bool) -> Arc<Self> {
        let mut page = Arc::into_inner(Self::new()).unwrap();
        page.answers = answers;
        page.cookies = Ok(cookies);
        page.incognito = incognito;
        Arc::new(page)
    }

    /// A page that can be read, on a site without cookies, with something of it changed.
    fn changed(change: impl FnOnce(&mut Self)) -> Arc<Self> {
        let readable = Self::with(vec![("maxNodes", READ.into())], false, false);
        let mut page = Arc::into_inner(readable).unwrap();
        change(&mut page);
        Arc::new(page)
    }

    /// A person touches the page after an agent used it.
    fn take_from_an_agent(&self) {
        self.handoff.agent_may_drive().unwrap();
        self.handoff.note(PersonInput::Press);
    }
}

impl Page for FakePage {
    fn incognito(&self) -> bool {
        self.incognito
    }
    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }
    fn navigate(&self, target: &Target) -> Result<(), HostError> {
        self.navigated.lock().unwrap().push(target.clone());
        Ok(())
    }
    fn info(&self) -> PageInfo {
        self.info.lock().unwrap().clone()
    }
    fn run_script(&self, source: &str) -> Result<String, HostError> {
        self.asked.lock().unwrap().push(source.to_owned());
        if self.bump_on_script {
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
        self.answers
            .iter()
            .find(|(prefix, _)| source.contains(prefix))
            .map(|(_, answer)| answer.clone())
            .ok_or(HostError::Internal("no answer"))
    }
    fn picture(&self) -> Result<Picture, HostError> {
        if self.bump_on_picture {
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
        Ok(Picture {
            width: 50,
            height: 40,
            stride: 200,
            bytes: vec![200; 200 * 40],
        })
    }
    fn wheel(&self, _: f64, _: f64, _: f64) {}
    fn handoff(&self) -> &Handoff {
        &self.handoff
    }
    fn has_cookies(&self, _: &str) -> Result<bool, HostError> {
        self.cookies.clone()
    }
}

struct Registry(Arc<FakePage>);

impl Pages for Registry {
    fn page(&self, pane_id: &str) -> Option<Arc<dyn Page>> {
        (pane_id == "pane-1").then(|| self.0.clone() as Arc<dyn Page>)
    }
}

fn command(kind: WebCommandKind, session: &str, args: Value) -> WebCommandParams {
    let mut args = args;
    args["_soyehtAccess"] = json!({"session": session, "evaluation": false});
    WebCommandParams {
        pane_id: "pane-1".into(),
        command: kind,
        args,
        timeout_ms: 1000,
        operation_key: "op".into(),
    }
}

/// The engine's own command: the access note carries `"background": true`.
fn background_command(kind: WebCommandKind, session: &str, args: Value) -> WebCommandParams {
    let mut params = command(kind, session, args);
    params.args["_soyehtAccess"]["background"] = json!(true);
    params
}

fn host(page: &Arc<FakePage>) -> Host {
    Host::new(Arc::new(Registry(page.clone())))
}

fn value(outcome: &Outcome) -> &Value {
    outcome.result.as_ref().unwrap().value.as_ref().unwrap()
}

fn error_kind(outcome: &Outcome) -> ErrorKind {
    outcome.result.as_ref().unwrap_err().data.kind.clone()
}

const READ: &str = r#"{"nodes":[{"ref":"e1","role":"heading","name":"News","state":"","value":null,"rect":{"x":1,"y":2,"width":30,"height":10},"parentRef":null},{"ref":"e2","role":"link","name":"A story","state":"","value":"https://example.com/a","rect":{"x":1,"y":20,"width":30,"height":10},"parentRef":"e1"}],"truncated":false}"#;

fn snapshot_of(page: &Arc<FakePage>, args: Value) -> Outcome {
    host(page).execute(&command(WebCommandKind::Snapshot, "human", args))
}

#[test]
fn a_snapshot_is_the_page_read_in_the_world_the_page_cannot_see() {
    let page = FakePage::with(vec![("maxNodes", READ.into())], false, false);
    let outcome = snapshot_of(&page, json!({}));
    let snapshot = value(&outcome);
    assert_eq!(snapshot["navigationGeneration"], "7");
    assert_eq!(snapshot["title"], "Example");
    assert_eq!(snapshot["url"], "https://example.com/");
    assert_eq!(snapshot["truncated"], false);
    assert_eq!(snapshot["nodes"][1]["value"], "https://example.com/a");
    assert_eq!(snapshot["nodes"][1]["parentRef"], "e1");
    assert!(outcome.attachment.is_none());
    assert_eq!(page.asked.lock().unwrap().len(), 1);
}

#[test]
fn a_snapshot_that_asks_for_a_screenshot_carries_its_picture_before_the_result() {
    let page = FakePage::with(vec![("maxNodes", READ.into())], false, false);
    let outcome = snapshot_of(&page, json!({"screenshot": true}));
    let (reference, bytes) = outcome.attachment.as_ref().unwrap();
    assert_eq!(
        value(&outcome)["screenshot"]["attachmentId"],
        reference.attachment_id
    );
    assert_eq!(&bytes[..4], b"\x89PNG");
    assert_eq!(reference.bytes, bytes.len().to_string());
}

#[test]
fn a_screenshot_is_the_picture_of_what_the_pane_shows() {
    let page = FakePage::new();
    let visible = host(&page).execute(&command(WebCommandKind::Screenshot, "human", json!({})));
    let bytes = &visible.attachment.as_ref().unwrap().1;
    assert_eq!(::image::load_from_memory(bytes).unwrap().height(), 40);
    assert_eq!(value(&visible)["image"]["name"], "screenshot.png");
}

#[test]
fn an_agent_is_refused_while_a_person_has_the_pane_and_a_person_is_not() {
    let page = FakePage::with(vec![("maxNodes", READ.into())], false, false);
    page.take_from_an_agent();
    let agent = host(&page).execute(&command(WebCommandKind::Snapshot, "granted", json!({})));
    assert_eq!(error_kind(&agent), ErrorKind::HumanTookOver);
    // What the agent is told, word for word.
    assert_eq!(
        agent.result.unwrap_err().message,
        "A person has control of this web pane. Wait for hand-back."
    );
    let person = host(&page).execute(&command(WebCommandKind::Snapshot, "human", json!({})));
    assert!(person.result.is_ok());
    page.handoff.hand_back();
    let agent = host(&page).execute(&command(WebCommandKind::Snapshot, "granted", json!({})));
    assert!(agent.result.is_ok());
}

#[test]
fn the_engines_own_reload_goes_while_a_person_has_the_pane_and_does_not_take_it_over() {
    let page = FakePage::new();
    page.take_from_an_agent();
    let reload = background_command(
        WebCommandKind::Navigate,
        "human",
        json!({"action": "reload"}),
    );
    let outcome = host(&page).execute(&reload);
    assert_eq!(value(&outcome)["accepted"], true);
    assert_eq!(*page.navigated.lock().unwrap(), [Target::Reload]);
    // It is no act of a person's, and no hand-back either: the pane stays as it was.
    assert!(page.handoff.person_has_control());
    page.handoff.hand_back();
    host(&page).execute(&reload);
    assert!(!page.handoff.person_has_control());
}

#[test]
fn the_background_note_is_read_as_true_only_and_is_a_persons_session_only() {
    let page = FakePage::new();
    page.take_from_an_agent();
    let agent = host(&page).execute(&command(WebCommandKind::Snapshot, "granted", json!({})));
    assert_eq!(error_kind(&agent), ErrorKind::HumanTookOver);
    // A background note that is not `true` is not one: an agent's reload is still refused.
    for note in [json!(false), json!("true"), json!(1), Value::Null] {
        let mut params = command(
            WebCommandKind::Navigate,
            "granted",
            json!({"action": "reload"}),
        );
        params.args["_soyehtAccess"]["background"] = note;
        assert_eq!(
            error_kind(&host(&page).execute(&params)),
            ErrorKind::HumanTookOver
        );
    }
    // The engine's own reload has no agent's session: one that claims it is invalid.
    let claimed = background_command(
        WebCommandKind::Navigate,
        "granted",
        json!({"action": "reload"}),
    );
    let outcome = host(&page).execute(&claimed);
    assert_eq!(error_kind(&outcome), ErrorKind::InternalError);
    assert_eq!(
        outcome.result.unwrap_err().message,
        "The web command access is invalid."
    );
    assert!(page.navigated.lock().unwrap().is_empty());
}

/// The note counts for the engine's reload and for nothing else: any other command is what its
/// session says, so an agent's is still asked about the hand-off and a person's still is not.
#[test]
fn the_background_note_on_any_other_command_is_ignored() {
    let page = FakePage::with(vec![("maxNodes", READ.into())], false, false);
    page.take_from_an_agent();
    let others = [
        (WebCommandKind::Snapshot, json!({})),
        (
            WebCommandKind::Navigate,
            json!({"url": "https://example.com/x"}),
        ),
        (WebCommandKind::Navigate, json!({"action": "back"})),
        (
            WebCommandKind::Navigate,
            json!({"action": "reload_ignoring_cache"}),
        ),
        // A reload that also names an address is a navigation to that address.
        (
            WebCommandKind::Navigate,
            json!({"action": "reload", "url": "https://example.com/x"}),
        ),
        (WebCommandKind::Scroll, json!({})),
        (WebCommandKind::Screenshot, json!({})),
    ];
    for (kind, args) in others {
        // The session is read as it stands: an agent's is held by the hand-off check, with the
        // note or without it.
        let mut plain = command(kind.clone(), "granted", args.clone());
        assert_eq!(
            error_kind(&host(&page).execute(&plain)),
            ErrorKind::HumanTookOver,
            "{kind:?}"
        );
        plain.args["_soyehtAccess"]["background"] = json!(true);
        assert_eq!(
            error_kind(&host(&page).execute(&plain)),
            ErrorKind::HumanTookOver,
            "{kind:?}"
        );
    }
    assert!(page.navigated.lock().unwrap().is_empty());
    // A person's command with the note is a person's command: the person has the pane and it
    // goes, and it is not the engine's own, so it takes the pane no further than it was.
    let outcome = host(&page).execute(&background_command(
        WebCommandKind::Navigate,
        "human",
        json!({"url": "https://example.com/x"}),
    ));
    assert_eq!(value(&outcome)["accepted"], true);
    assert_eq!(
        *page.navigated.lock().unwrap(),
        [Target::Url("https://example.com/x".into())]
    );
}

#[test]
fn a_navigation_goes_to_an_address_or_back_forward_or_again() {
    let page = FakePage::new();
    let host = host(&page);
    for args in [
        json!({"url": "https://example.com/next"}),
        json!({"action": "back"}),
        json!({"action": "forward"}),
        json!({"action": "reload"}),
        json!({"action": "reload_ignoring_cache"}),
    ] {
        let outcome = host.execute(&command(WebCommandKind::Navigate, "human", args));
        assert_eq!(value(&outcome)["accepted"], true);
    }
    assert_eq!(
        *page.navigated.lock().unwrap(),
        [
            Target::Url("https://example.com/next".into()),
            Target::Back,
            Target::Forward,
            Target::Reload,
            Target::ReloadIgnoringCache
        ]
    );
    let refused = host.execute(&command(WebCommandKind::Navigate, "human", json!({})));
    assert_eq!(error_kind(&refused), ErrorKind::NavigationRefused);
}

#[test]
fn an_agent_not_yet_allowed_waits_for_the_person_when_the_site_has_or_may_have_cookies() {
    let unread = Err(HostError::Internal("the cookies could not be read"));
    for cookies in [Ok(true), unread] {
        let page = FakePage::changed(|page| page.cookies = cookies);
        let outcome = host(&page).execute(&command(WebCommandKind::Snapshot, "probe", json!({})));
        let result = outcome.result.unwrap();
        assert_eq!(result.cookies_present, Some(true));
        assert!(result.value.is_none());
        assert!(page.asked.lock().unwrap().is_empty());
    }
}

#[test]
fn a_snapshot_aborts_as_stale_when_the_page_navigates_mid_capture() {
    for on_picture in [false, true] {
        let page = FakePage::changed(|page| {
            page.bump_on_script = !on_picture;
            page.bump_on_picture = on_picture;
        });
        let outcome = snapshot_of(&page, json!({"screenshot": on_picture}));
        assert_eq!(error_kind(&outcome), ErrorKind::StaleReference);
    }
}

#[test]
fn a_site_without_cookies_is_read_at_once_and_says_so() {
    let page = FakePage::with(vec![("maxNodes", READ.into())], false, false);
    let outcome = host(&page).execute(&command(WebCommandKind::Snapshot, "probe", json!({})));
    let result = outcome.result.unwrap();
    assert_eq!(result.cookies_present, Some(false));
    assert!(result.value.is_some());
}

#[test]
fn the_session_of_the_command_must_fit_the_pane() {
    let private = FakePage::with(vec![], false, true);
    let ordinary = FakePage::new();
    for (page, session) in [
        (&private, "granted"),
        (&private, "probe"),
        (&ordinary, "incognito"),
        (&ordinary, "root"),
    ] {
        let outcome = host(page).execute(&command(WebCommandKind::Snapshot, session, json!({})));
        assert_eq!(error_kind(&outcome), ErrorKind::InternalError, "{session}");
    }
    let none = WebCommandParams {
        args: json!({}),
        ..command(WebCommandKind::Snapshot, "human", json!({}))
    };
    assert_eq!(
        error_kind(&host(&ordinary).execute(&none)),
        ErrorKind::InternalError
    );
}

#[test]
fn a_pane_without_a_page_and_a_command_not_served_yet_are_internal_errors_the_engine_accepts() {
    let page = FakePage::new();
    let host = host(&page);
    let mut elsewhere = command(WebCommandKind::Snapshot, "human", json!({}));
    elsewhere.pane_id = "pane-2".into();
    assert_eq!(
        error_kind(&host.execute(&elsewhere)),
        ErrorKind::InternalError
    );
    for kind in [
        WebCommandKind::Click,
        WebCommandKind::Type,
        WebCommandKind::Evaluate,
        WebCommandKind::Console,
        WebCommandKind::Network,
        WebCommandKind::Resize,
    ] {
        let outcome = host.execute(&command(kind, "human", json!({})));
        let error = outcome.result.unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::InternalError);
        assert_eq!(error.code, error_code(&ErrorKind::InternalError));
    }
}

#[test]
fn a_scroll_of_a_stale_reference_asks_for_a_new_snapshot() {
    let page = FakePage::with(vec![("scrollBy", "stale".into())], false, false);
    let outcome = host(&page).execute(&command(
        WebCommandKind::Scroll,
        "human",
        json!({"ref": "e4", "dy": 100}),
    ));
    assert_eq!(error_kind(&outcome), ErrorKind::StaleReference);
    let page = FakePage::with(vec![("scrollBy", "ok".into())], false, false);
    let outcome = host(&page).execute(&command(
        WebCommandKind::Scroll,
        "human",
        json!({"dy": 100}),
    ));
    assert_eq!(value(&outcome)["completed"], true);
}

#[test]
fn a_wait_matches_when_its_text_is_on_the_page_and_gives_up_at_its_time() {
    let page = FakePage::with(vec![("includes", "true".into())], false, false);
    let outcome = host(&page).execute(&command(
        WebCommandKind::Wait,
        "human",
        json!({"text": "ready"}),
    ));
    assert_eq!(value(&outcome)["matched"], true);
    let page = FakePage::with(vec![("includes", "false".into())], false, false);
    let mut wait = command(WebCommandKind::Wait, "human", json!({"text": "ready"}));
    wait.timeout_ms = 300;
    assert_eq!(value(&host(&page).execute(&wait))["matched"], false);
}

#[test]
fn a_wait_for_network_idle_waits_for_the_page_to_stop_loading() {
    let page = FakePage::new();
    page.info.lock().unwrap().loading = true;
    let mut wait = command(WebCommandKind::Wait, "human", json!({"networkIdle": true}));
    wait.timeout_ms = 300;
    assert_eq!(value(&host(&page).execute(&wait))["matched"], false);
    page.info.lock().unwrap().loading = false;
    wait.timeout_ms = 3000;
    assert_eq!(value(&host(&page).execute(&wait))["matched"], true);
}

#[test]
fn the_text_of_a_response_is_clipped_on_a_character_boundary() {
    assert_eq!(clip("ação", 3), "aç");
    assert_eq!(clip("ação", 2), "a");
    assert_eq!(clip("abc", 10), "abc");
}

/// A registry whose page appears only after it has been asked for a few times: the window makes
/// the page of a pane when it applies the event that announces it.
struct LateRegistry {
    page: Arc<FakePage>,
    asked: Mutex<u32>,
    appears_at: u32,
}

impl Pages for LateRegistry {
    fn page(&self, pane_id: &str) -> Option<Arc<dyn Page>> {
        let mut asked = self.asked.lock().unwrap();
        *asked += 1;
        (pane_id == "pane-1" && *asked >= self.appears_at)
            .then(|| self.page.clone() as Arc<dyn Page>)
    }
}

#[test]
fn a_command_for_a_pane_the_window_is_still_making_waits_for_its_page() {
    let page = FakePage::new();
    let host = Host {
        pages: Arc::new(LateRegistry {
            page: page.clone(),
            asked: Mutex::new(0),
            appears_at: 4,
        }),
        page_wait: Duration::from_secs(5),
    };
    let args = json!({"url": "https://example.com/first"});
    let outcome = host.execute(&command(WebCommandKind::Navigate, "probe", args));
    assert_eq!(value(&outcome)["accepted"], true);
    assert_eq!(
        *page.navigated.lock().unwrap(),
        [Target::Url("https://example.com/first".into())]
    );
}

#[test]
fn a_pane_that_never_gets_a_page_is_refused_when_the_wait_ends() {
    let host = Host {
        pages: Arc::new(LateRegistry {
            page: FakePage::new(),
            asked: Mutex::new(0),
            appears_at: u32::MAX,
        }),
        page_wait: Duration::from_millis(100),
    };
    let args = json!({"url": "https://example.com/first"});
    let outcome = host.execute(&command(WebCommandKind::Navigate, "human", args));
    assert_eq!(error_kind(&outcome), ErrorKind::InternalError);
}
