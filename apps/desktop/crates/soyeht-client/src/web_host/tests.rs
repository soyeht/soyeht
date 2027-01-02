use super::*;
use serde_json::json;
use soyeht_protocol::WebCommandKind;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

/// A page that answers from a table and remembers what it was asked.
pub(super) struct FakePage {
    incognito: bool,
    cookies: Result<bool, HostError>,
    generation: AtomicU64,
    bump_on_script: bool,
    bump_on_picture: bool,
    info: Mutex<PageInfo>,
    loading_url: Mutex<Option<String>>,
    change_url_on_script: Option<String>,
    take_over_on_script: bool,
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
            loading_url: Mutex::new(None),
            change_url_on_script: None,
            take_over_on_script: false,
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
    pub(super) fn changed(change: impl FnOnce(&mut Self)) -> Arc<Self> {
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
        if let Some(url) = &self.change_url_on_script {
            self.info.lock().unwrap().url = url.clone();
        }
        if self.take_over_on_script {
            self.handoff.note(PersonInput::Press);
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
    fn loading_url(&self) -> Option<String> {
        self.loading_url.lock().unwrap().clone()
    }
}

struct Registry(Arc<FakePage>);

impl Pages for Registry {
    fn page(&self, pane_id: &str) -> Option<Arc<dyn Page>> {
        (pane_id == "pane-1").then(|| self.0.clone() as Arc<dyn Page>)
    }
}

pub(super) fn command(kind: WebCommandKind, session: &str, args: Value) -> WebCommandParams {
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

pub(super) fn host(page: &Arc<FakePage>) -> Host {
    Host::new(Arc::new(Registry(page.clone())))
}

fn value(outcome: &Outcome) -> &Value {
    outcome.result.as_ref().unwrap().value.as_ref().unwrap()
}

pub(super) fn error_kind(outcome: &Outcome) -> ErrorKind {
    outcome.result.as_ref().unwrap_err().data.kind.clone()
}

const READ: &str = r#"{"nodes":[{"ref":"e1","role":"heading","name":"News","state":"","value":null,"rect":{"x":1,"y":2,"width":30,"height":10},"parentRef":null},{"ref":"e2","role":"link","name":"A story","state":"","value":"https://example.com/a","rect":{"x":1,"y":20,"width":30,"height":10},"parentRef":"e1"}],"truncated":false}"#;
const SCREEN: &str = concat!(
    r#"{"inner":false,"scrollTop":0,"scrollHeight":40,"viewWidth":50,"viewHeight":40,"#,
    r#""top":0,"bottom":40,"left":0,"right":50,"fixedTop":0,"fixedBottom":0}"#,
);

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
    let page = FakePage::with(
        vec![("maxNodes", READ.into()), ("fixedTop", SCREEN.into())],
        false,
        false,
    );
    page.take_from_an_agent();
    let agent = host(&page).execute(&command(WebCommandKind::Snapshot, "granted", json!({})));
    assert_eq!(error_kind(&agent), ErrorKind::HumanTookOver);
    // What the agent is told, word for word.
    assert_eq!(
        agent.result.unwrap_err().message,
        "A person has control of this web pane. Wait for hand-back."
    );
    for (kind, args) in [
        (WebCommandKind::Snapshot, json!({})),
        (WebCommandKind::Read, json!({})),
        (WebCommandKind::Screenshot, json!({"fullPage": true})),
    ] {
        let agent = host(&page).execute(&command(kind.clone(), "granted", args.clone()));
        assert_eq!(error_kind(&agent), ErrorKind::HumanTookOver, "{kind:?}");
        let person = host(&page).execute(&command(kind.clone(), "human", args));
        assert!(person.result.is_ok(), "{kind:?}");
    }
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
        // The probe did not drive the pane, so a person's input does not claim takeover.
        assert!(!page.handoff.note(PersonInput::Press));
        assert!(!page.handoff.person_has_control());
        let granted = host(&page).execute(&command(WebCommandKind::Snapshot, "granted", json!({})));
        assert!(granted.result.is_ok());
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
    // The page that leaves gives the script no answer at all.
    let page = FakePage::changed(|page| {
        page.bump_on_script = true;
        page.answers.clear();
    });
    let outcome = snapshot_of(&page, json!({}));
    assert_eq!(error_kind(&outcome), ErrorKind::StaleReference);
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
        turns: Turns::default(),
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
        turns: Turns::default(),
    };
    let args = json!({"url": "https://example.com/first"});
    let outcome = host.execute(&command(WebCommandKind::Navigate, "human", args));
    assert_eq!(error_kind(&outcome), ErrorKind::InternalError);
}

/// An agent's command that the engine decided for `site`.
fn for_site(kind: WebCommandKind, args: Value, site: &str) -> WebCommandParams {
    let mut asked = command(kind, "granted", args);
    asked.args[ACCESS_KEY]["site"] = json!(site);
    asked
}

impl FakePage {
    fn is_at(&self, url: &str, loading: Option<&str>) {
        self.info.lock().unwrap().url = url.into();
        *self.loading_url.lock().unwrap() = loading.map(str::to_owned);
    }

    fn arrives_after(self: &Arc<Self>, milliseconds: u64) -> std::thread::JoinHandle<()> {
        self.arrives_after_with(milliseconds, |_| {})
    }

    fn arrives_after_with(
        self: &Arc<Self>,
        milliseconds: u64,
        on_arrive: impl FnOnce(&Self) + Send + 'static,
    ) -> std::thread::JoinHandle<()> {
        let page = Arc::clone(self);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(milliseconds));
            assert!(page.asked.lock().unwrap().is_empty());
            on_arrive(&page);
            page.is_at("https://new.test/", None);
        })
    }
}

fn is_refused_for_its_site(outcome: Outcome) {
    assert_eq!(error_kind(&outcome), ErrorKind::StaleReference);
    assert_eq!(outcome.result.unwrap_err().message, SITE_CHANGED);
}

#[test]
fn a_command_for_another_site_is_refused_without_acting() {
    let page = FakePage::changed(|_| {});
    let asked = for_site(WebCommandKind::Snapshot, json!({}), "new.test");
    let started = Instant::now();
    page.is_at("https://old.test/", None);
    is_refused_for_its_site(host(&page).execute(&asked));
    page.is_at("https://new.test/", Some("https://old.test/"));
    is_refused_for_its_site(host(&page).execute(&asked));
    // Nothing is on its way to wait for.
    assert!(started.elapsed() < Duration::from_millis(500));
    // Not even the cookies of the other site are looked at.
    let mut probe = asked;
    probe.args[ACCESS_KEY]["session"] = json!("probe");
    is_refused_for_its_site(host(&page).execute(&probe));
    assert!(page.asked.lock().unwrap().is_empty());

    // An older engine names no site.
    let unnamed = command(WebCommandKind::Snapshot, "granted", json!({}));
    assert!(host(&page).execute(&unnamed).result.is_ok());
}

fn page_moving_on_script(answer: (&'static str, &str)) -> Arc<FakePage> {
    let page = FakePage::with(vec![(answer.0, answer.1.into())], false, false);
    let mut page = Arc::into_inner(page).unwrap();
    page.change_url_on_script = Some("https://other.test/".into());
    Arc::new(page)
}

#[test]
fn a_wait_whose_page_moves_to_another_site_refuses_instead_of_returning() {
    let page = page_moving_on_script(("includes", "true"));
    let wait = for_site(WebCommandKind::Wait, json!({"text":"ready"}), "example.com");
    is_refused_for_its_site(host(&page).execute(&wait));
}

#[test]
fn a_scroll_whose_page_moves_to_another_site_refuses_instead_of_returning() {
    let page = page_moving_on_script(("scrollBy", "ok"));
    let scroll = for_site(WebCommandKind::Scroll, json!({"dy": 100}), "example.com");
    is_refused_for_its_site(host(&page).execute(&scroll));
}

#[test]
fn an_agent_command_that_waited_for_its_site_stops_if_a_person_took_the_pane() {
    let page = FakePage::changed(|_| {});
    page.is_at("https://old.test/", Some("https://new.test/"));
    let asked = for_site(WebCommandKind::Snapshot, json!({}), "new.test");
    let arrival = page.arrives_after_with(60, |page| {
        page.handoff.note(PersonInput::Press);
    });
    let outcome = host(&page).execute(&asked);
    arrival.join().unwrap();
    assert_eq!(error_kind(&outcome), ErrorKind::HumanTookOver);
    assert!(page.asked.lock().unwrap().is_empty());
}

#[test]
fn an_agent_wait_stops_when_a_person_takes_the_pane_and_a_persons_wait_does_not() {
    let page = FakePage::with(vec![("includes", "false".into())], false, false);
    let mut page = Arc::into_inner(page).unwrap();
    page.take_over_on_script = true;
    let page = Arc::new(page);
    let wait = command(WebCommandKind::Wait, "granted", json!({"text": "never"}));
    let outcome = host(&page).execute(&wait);
    assert_eq!(error_kind(&outcome), ErrorKind::HumanTookOver);

    let mut person_wait = command(WebCommandKind::Wait, "human", json!({"text": "never"}));
    person_wait.timeout_ms = 300;
    assert_eq!(value(&host(&page).execute(&person_wait))["matched"], false);
}

#[test]
fn the_site_of_a_page_is_compared_as_the_engine_reads_it() {
    use SiteCheck::{Arriving, Mismatch, Ready};
    for (page, loading, site, expected) in [
        ("https://other.test/", "", None, Ready),
        ("https://NEW.TEST:8443/a", "", Some("new.test"), Ready),
        (
            "http://[::1]:3000/",
            "http://[::1]:3000/next",
            Some("[::1]"),
            Ready,
        ),
        (
            "https://old.test/",
            "https://new.test/",
            Some("new.test"),
            Arriving,
        ),
        ("", "https://new.test/", Some("new.test"), Arriving),
        (
            "about:blank",
            "https://new.test/",
            Some("new.test"),
            Arriving,
        ),
        (
            "https://new.test/",
            "https://other.test/",
            Some("new.test"),
            Mismatch,
        ),
        (
            "https://old.test/",
            "https://third.test/",
            Some("new.test"),
            Mismatch,
        ),
        ("https://old.test/", "", Some("new.test"), Mismatch),
        ("", "", Some("new.test"), Mismatch),
        (r"https://new.test/a?b=\c", "", Some("new.test"), Ready),
    ] {
        let given = |address: &'static str| (!address.is_empty()).then_some(address);
        let found = site_check(given(page), given(loading), site);
        assert_eq!(found, expected, "{page} {loading}");
    }
}

#[test]
fn a_command_waits_for_the_page_of_its_site_and_does_not_run_on_the_old_one() {
    let page = FakePage::changed(|_| {});
    page.is_at("https://old.test/", Some("https://new.test/"));
    let mut asked = for_site(WebCommandKind::Snapshot, json!({}), "new.test");
    asked.timeout_ms = 80;
    is_refused_for_its_site(host(&page).execute(&asked));

    asked.timeout_ms = 30_000;
    let arrival = page.arrives_after(60);
    let outcome = host(&page).execute(&asked);
    arrival.join().unwrap();
    assert_eq!(value(&outcome)["url"], "https://new.test/");
}

#[test]
fn a_wait_has_one_time_limit_for_its_page_and_its_condition() {
    let page = FakePage::with(vec![("includes", "false".into())], false, false);
    page.is_at("https://old.test/", Some("https://new.test/"));
    let mut wait = for_site(WebCommandKind::Wait, json!({"text":"never"}), "new.test");
    wait.timeout_ms = 2_000;
    let started = Instant::now();
    let arrival = page.arrives_after(1_000);
    let outcome = host(&page).execute(&wait);
    arrival.join().unwrap();
    assert_eq!(value(&outcome)["matched"], false);
    assert!(started.elapsed() < Duration::from_millis(2_900));
}
