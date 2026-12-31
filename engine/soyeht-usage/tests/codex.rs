#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::json;
use soyeht_protocol::{UsageProvider, UsageSource, UsageState, UsageUnavailableReason};
use soyeht_usage::{
    Planner, ReadHints, RefreshOutcome, TransientFailure, Trigger,
    host::{HttpResult, Platform, RpcRun},
};
use std::sync::Arc;
use support::{Call, FakeHost};

const NOW: u64 = 1_790_000_000;
const USAGE: &str = "https://chatgpt.com/backend-api/wham/usage";
const WHOAMI: &str = "https://auth.openai.com/api/accounts/v1/user-auth-credential/whoami";

fn access_token(expires: u64) -> String {
    let claims = URL_SAFE_NO_PAD.encode(
        json!({"exp": expires, "https://api.openai.com/auth": {"chatgpt_account_id": "acct-fixture"}})
            .to_string(),
    );
    format!("eyJhbGciOiJSUzI1NiJ9.{claims}.signature")
}

fn login(expires: u64) -> Vec<u8> {
    json!({"tokens": {"access_token": access_token(expires), "refresh_token": "rt-unused", "id_token": "x.e30.y"}, "last_refresh": "2026-09-30T00:00:00Z"})
        .to_string()
        .into_bytes()
}

fn rate_limits() -> serde_json::Value {
    serde_json::from_slice(include_bytes!("fixtures/codex-app-server-rate-limits.json")).unwrap()
}

fn header<'a>(call: &'a Call, name: &str) -> Option<&'a str> {
    let Call::Http { headers, .. } = call else {
        return None;
    };
    headers
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// Another refresh of Codex by a planner that has read before, with no hint from the engine.
fn again(planner: &Planner, trigger: Trigger, now_sec: u64, fetched_at: &str) -> RefreshOutcome {
    planner.refresh(
        &UsageProvider::Codex,
        trigger,
        now_sec,
        fetched_at,
        &ReadHints::default(),
    )
}

#[test]
fn chain_order_is_access_token_then_login_then_app_server() {
    let planner = Planner::new(Arc::new(FakeHost::new(Platform::Linux)));
    assert_eq!(
        planner.sources(&UsageProvider::Codex),
        vec![
            UsageSource::CodexAccessToken,
            UsageSource::CodexAccountEndpoint,
            UsageSource::CodexAppServer
        ]
    );
}

/// The Codex reading a login file gets when the usage endpoint answers `body`, and the host,
/// to see what was asked.
fn endpoint_reading(body: &[u8]) -> (Arc<FakeHost>, soyeht_usage::Reading) {
    let host = Arc::new(
        FakeHost::new(Platform::Linux)
            .file(".codex/auth.json", &login(NOW + 86_400))
            .respond(USAGE, 200, body),
    );
    let reading =
        support::read_once(&host, UsageProvider::Codex, Trigger::Automatic, NOW, "now").reading;
    (host, reading)
}

#[test]
fn login_file_reads_the_chatgpt_usage_endpoint_with_the_account_header() {
    let (host, reading) = endpoint_reading(include_bytes!("fixtures/codex-wham-usage.json"));
    assert_eq!(reading.source, UsageSource::CodexAccountEndpoint);
    let primary = reading.primary.unwrap();
    assert_eq!((primary.used, primary.label.as_str()), (0.08, "5-hour"));
    assert_eq!(primary.resets_at, "2026-10-03T21:20:00Z");
    assert_eq!(reading.secondary.unwrap().used, 0.27);
    let calls = host.calls();
    assert_eq!(
        header(&calls[0], "ChatGPT-Account-Id"),
        Some("acct-fixture")
    );
    assert_eq!(header(&calls[0], "Accept"), Some("application/json"));
    assert_eq!(host.rpc_runs(), 0);
}

/// A plan with one long window and no five-hour or weekly one: the window is named for what
/// it is, not left as the unnamed "current" one.
#[test]
fn a_thirty_day_window_alone_is_the_monthly_one() {
    let (_, reading) = endpoint_reading(include_bytes!("fixtures/codex-wham-usage-monthly.json"));
    let primary = reading.primary.unwrap();
    assert_eq!((primary.used, primary.label.as_str()), (1.0, "Monthly"));
    assert_eq!(primary.resets_at, "2026-10-10T06:13:20Z");
    assert!(reading.secondary.is_none());
}

/// The primary window's name after the monthly fixture, changed by `edit`.
fn monthly_name(edit: impl FnOnce(&mut serde_json::Value)) -> String {
    let mut body: serde_json::Value =
        serde_json::from_slice(include_bytes!("fixtures/codex-wham-usage-monthly.json")).unwrap();
    edit(&mut body);
    let (_, reading) = endpoint_reading(body.to_string().as_bytes());
    reading.primary.unwrap().label
}

/// The reply as it is when the window is used up and credits pay for what follows.
fn credits_pay(body: &mut serde_json::Value) {
    body["rate_limit"]["allowed"] = json!(true);
    body["rate_limit"]["limit_reached"] = json!(false);
    body["credits"] = json!({"has_credits": true, "unlimited": false, "balance": "7"});
}

/// The monthly fixture with credits paying, and `credits` in place of theirs.
fn name_with_credits(credits: &serde_json::Value) -> String {
    monthly_name(|body| {
        credits_pay(body);
        body["credits"] = credits.clone();
    })
}

/// The monthly fixture with credits paying, and `value` at `pointer` (`None` takes it away).
fn name_with(pointer: &str, value: Option<serde_json::Value>) -> String {
    monthly_name(|body| {
        credits_pay(body);
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        if body.pointer(parent).is_none() {
            body[&parent[1..]] = json!({});
        }
        let object = body.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        match value {
            Some(value) => object.insert(key.to_owned(), value),
            None => object.remove(key),
        };
    })
}

#[test]
fn a_full_window_that_credits_pay_for_says_so() {
    assert_eq!(monthly_name(credits_pay), "Monthly, on credits");
    for credits in [
        json!({"has_credits": true, "unlimited": true}),
        json!({"has_credits": true, "unlimited": false, "balance": "0.5"}),
        json!({"has_credits": true, "unlimited": false, "balance": 7}),
    ] {
        let name = name_with_credits(&credits);
        assert_eq!(name, "Monthly, on credits", "{credits}");
    }
}

#[test]
fn a_full_window_keeps_its_plain_name_without_credits_left() {
    for credits in [
        json!(null),
        json!({}),
        json!({"has_credits": false, "unlimited": false, "balance": "7"}),
        json!({"has_credits": false, "unlimited": true}),
        json!({"unlimited": true, "balance": "7"}),
        json!({"has_credits": "true", "unlimited": false, "balance": "7"}),
        json!({"has_credits": true, "unlimited": false, "balance": "0"}),
        json!({"has_credits": true, "unlimited": false, "balance": ""}),
        json!({"has_credits": true, "unlimited": false, "balance": "a lot"}),
        json!({"has_credits": true, "unlimited": false, "balance": null}),
        json!({"has_credits": true, "unlimited": false}),
        json!({"has_credits": true, "unlimited": "true"}),
    ] {
        let name = name_with_credits(&credits);
        assert_eq!(name, "Monthly", "{credits}");
    }
    assert_eq!(name_with("/credits", None), "Monthly");
}

/// The endpoint has to state that the work goes on: a flag that is missing, null or of another
/// type is not a yes.
#[test]
fn a_full_window_keeps_its_plain_name_without_both_flags_saying_the_work_goes_on() {
    for flag in ["/rate_limit/allowed", "/rate_limit/limit_reached"] {
        for value in [None, Some(json!(null)), Some(json!("false"))] {
            let name = name_with(flag, value.clone());
            assert_eq!(name, "Monthly", "{flag} {value:?}");
        }
    }
}

/// A reply that says a limit is reached means the person is stopped, credits or not.
#[test]
fn a_full_window_keeps_its_plain_name_when_a_limit_is_reached() {
    for (pointer, value) in [
        ("/rate_limit/limit_reached", json!(true)),
        ("/rate_limit/allowed", json!(false)),
        ("/spend_control/reached", json!(true)),
        ("/spend_control/reached", json!("no")),
        (
            "/rate_limit_reached_type",
            json!({"kind": "rate_limit_reached"}),
        ),
    ] {
        let name = name_with(pointer, Some(value.clone()));
        assert_eq!(name, "Monthly", "{pointer} {value}");
    }
}

#[test]
fn a_window_with_room_left_keeps_its_plain_name_beside_credits() {
    let name = monthly_name(|body| {
        credits_pay(body);
        body["rate_limit"]["primary_window"]["used_percent"] = json!(99);
    });
    assert_eq!(name, "Monthly");
}

#[test]
fn personal_access_token_asks_whoami_first() {
    let host = Arc::new(
        FakeHost::new(Platform::MacOs)
            .file(
                ".codex/auth.json",
                br#"{"personal_access_token":"pat-fixture"}"#,
            )
            .respond(
                WHOAMI,
                200,
                br#"{"chatgpt_account_id":"acct-pat","email":"x"}"#,
            )
            .respond(USAGE, 200, include_bytes!("fixtures/codex-wham-usage.json")),
    );
    let reading =
        support::read_once(&host, UsageProvider::Codex, Trigger::Automatic, NOW, "now").reading;
    assert_eq!(reading.source, UsageSource::CodexAccessToken);
    let calls = host.calls();
    assert_eq!(host.http_urls(), vec![WHOAMI.to_owned(), USAGE.to_owned()]);
    assert_eq!(header(&calls[0], "originator"), Some("codex_cli_rs"));
    assert_eq!(header(&calls[1], "ChatGPT-Account-Id"), Some("acct-pat"));
}

#[test]
fn a_login_codex_must_refresh_goes_to_the_app_server() {
    let (host, reading) = app_server_reading(vec![
        Ok(json!({})),
        Ok(json!({"account": null, "requiresOpenaiAuth": true})),
        Ok(rate_limits()),
    ]);
    assert_eq!(reading.source, UsageSource::CodexAppServer);
    assert_eq!(reading.primary.unwrap().used, 0.08);
    assert!(host.http_urls().is_empty(), "an expiring token was sent");
    let Some(Call::Rpc {
        program,
        args,
        methods,
        ..
    }) = host.calls().pop()
    else {
        panic!("no app server");
    };
    assert_eq!(program, "codex");
    assert_eq!(args, ["-s", "read-only", "-a", "never", "app-server"]);
    assert_eq!(
        methods,
        [
            "initialize",
            "initialized",
            "account/read",
            "account/rateLimits/read"
        ]
    );
}

/// The Codex reading after an expiring login sent the planner to the app server, which answers
/// with `results`; the host, to see what was asked.
fn app_server_reading(
    results: Vec<Result<serde_json::Value, String>>,
) -> (Arc<FakeHost>, soyeht_usage::Reading) {
    let host = FakeHost::new(Platform::Linux).file(".codex/auth.json", &login(NOW + 60));
    host.rpc.lock().unwrap().push_back(RpcRun::Results(results));
    let host = Arc::new(host);
    let reading =
        support::read_once(&host, UsageProvider::Codex, Trigger::Automatic, NOW, "now").reading;
    (host, reading)
}

/// The app server sends `resetsAt` as a string of Unix seconds (issue 398); the reading still
/// carries the wire's ISO 8601 text, so every client shows when the window resets.
#[test]
fn the_app_server_reset_time_as_a_string_of_unix_seconds_reaches_the_wire_as_iso() {
    let mut limits = rate_limits();
    for window in ["primary", "secondary"] {
        let seconds = limits["rateLimits"][window]["resetsAt"].to_string();
        limits["rateLimits"][window]["resetsAt"] = json!(seconds);
    }
    let (_, reading) = app_server_reading(vec![Ok(json!({})), Ok(json!({})), Ok(limits)]);
    assert_eq!(reading.primary.unwrap().resets_at, "2026-10-03T21:20:00Z");
    assert_eq!(reading.secondary.unwrap().resets_at, "2026-10-08T12:00:00Z");
}

/// The limits are asked for only after the app server was told to refresh its login, since a
/// token the usage endpoint refused is renewed by the refresh and not by the read.
#[test]
fn the_app_server_refreshes_its_login_before_reading_the_limits() {
    let (host, _) = app_server_reading(vec![Ok(json!({})), Ok(json!({})), Ok(rate_limits())]);
    let calls = host.rpc_calls();
    assert_eq!(calls[2].method, "account/read");
    assert_eq!(calls[2].params, json!({"refreshToken": true}));
    assert_eq!(calls[3].method, "account/rateLimits/read");
    assert!(calls[2].id < calls[3].id, "the refresh is answered first");
}

/// A token still refused after the refresh, with an error that says nothing of a sign-in, gives no
/// limits: the reading says the app server failed.
#[test]
fn an_error_answer_to_the_limits_is_an_app_server_failure() {
    let (_, failed) = app_server_reading(vec![
        Ok(json!({})),
        Err("internal failure".into()),
        Err("internal failure".into()),
    ]);
    assert_eq!(failed.state, UsageState::Unavailable);
    assert_eq!(
        failed.unavailable_reason,
        Some(UsageUnavailableReason::AppServerFailed)
    );
}

/// Only messages that explicitly say a sign-in is needed become `login_needed`; rate limits,
/// certificate errors, JSON syntax errors and host names stay ordinary app-server failures.
#[test]
fn an_app_server_auth_error_is_a_needed_sign_in() {
    let read = |message: &str| {
        let host = FakeHost::new(Platform::Linux);
        host.rpc.lock().unwrap().push_back(RpcRun::Results(vec![
            Ok(json!({})),
            Ok(json!({})),
            Err(message.into()),
        ]));
        support::read_once(
            &Arc::new(host),
            UsageProvider::Codex,
            Trigger::Automatic,
            NOW,
            "now",
        )
        .reading
    };
    for message in [
        "not logged in",
        "login required",
        "please log in again",
        "sign in to continue",
        "user signed out",
        "authentication required",
        "unauthorized",
        "token expired",
        "invalid refresh token",
    ] {
        let reading = read(message);
        assert_eq!(reading.state, UsageState::LoginNeeded, "{message}");
        assert_eq!(
            reading.unavailable_reason,
            Some(UsageUnavailableReason::LoginNeeded),
            "{message}"
        );
    }
    for message in [
        "rate limit exceeded: token bucket empty",
        "x509: certificate signed by unknown authority",
        "JSON parse error: unexpected token '}' at line 401",
        "failed to connect to auth.openai.com:443",
        "internal server error",
    ] {
        let reading = read(message);
        assert_eq!(reading.state, UsageState::Unavailable, "{message}");
        assert_eq!(
            reading.unavailable_reason,
            Some(UsageUnavailableReason::AppServerFailed),
            "{message}"
        );
    }
}

/// A refused refresh does not stop the limits from being read.
#[test]
fn a_refused_refresh_still_reads_the_limits() {
    let (_, reading) = app_server_reading(vec![
        Ok(json!({})),
        Err("token expired".into()),
        Ok(rate_limits()),
    ]);
    assert_eq!(reading.state, UsageState::Ok);
    assert_eq!(reading.source, UsageSource::CodexAppServer);
}

#[test]
fn empty_limits_keep_a_sign_in_error_from_account_read() {
    for account_reply in [
        Err("token expired".into()),
        Ok(json!({"account": null, "requiresOpenaiAuth": true})),
    ] {
        let (_, reading) = app_server_reading(vec![
            Ok(json!({})),
            account_reply,
            Ok(json!({"rateLimits": {}})),
        ]);
        assert_eq!(reading.state, UsageState::LoginNeeded);
        assert_eq!(
            reading.unavailable_reason,
            Some(UsageUnavailableReason::LoginNeeded)
        );
    }
    let (_, invalid) = app_server_reading(vec![
        Ok(json!({})),
        Ok(json!({})),
        Ok(json!({"rateLimits": {}})),
    ]);
    assert_eq!(
        invalid.unavailable_reason,
        Some(UsageUnavailableReason::InvalidResponse)
    );
}

#[test]
fn a_network_error_does_not_start_an_app_server() {
    let host = Arc::new(
        FakeHost::new(Platform::Linux)
            .file(".codex/auth.json", &login(NOW + 86_400))
            .respond_with(USAGE, HttpResult::TransportFailed),
    );
    let outcome = support::read_once(&host, UsageProvider::Codex, Trigger::Automatic, NOW, "now");
    assert_eq!(outcome.reading.state, UsageState::Unavailable);
    assert_eq!(
        outcome.reading.unavailable_reason,
        Some(UsageUnavailableReason::NetworkError)
    );
    assert_eq!(outcome.transient, Some(TransientFailure::Network));
    assert_eq!(host.rpc_runs(), 0);
}

/// A computer with no login file, whose app server fails twice.
fn failing_app_server() -> (Arc<FakeHost>, Planner) {
    let host = FakeHost::new(Platform::Linux);
    host.rpc
        .lock()
        .unwrap()
        .extend([RpcRun::Failed, RpcRun::Failed]);
    let host = Arc::new(host);
    let planner = Planner::new(host.clone());
    (host, planner)
}

#[test]
fn a_failed_app_server_is_not_restarted_by_the_background_for_thirty_minutes() {
    let (host, planner) = failing_app_server();
    let first = again(&planner, Trigger::Automatic, NOW, "a");
    assert_eq!(
        first.reading.unavailable_reason,
        Some(UsageUnavailableReason::AppServerFailed)
    );
    again(&planner, Trigger::Automatic, NOW + 1_799, "b");
    assert_eq!(host.rpc_runs(), 1);
    again(&planner, Trigger::Manual, NOW + 1_800, "c");
    assert_eq!(host.rpc_runs(), 2);
}

#[test]
fn a_clock_jump_backwards_clears_a_cooldown() {
    let (host, planner) = failing_app_server();
    again(&planner, Trigger::Automatic, NOW, "a");
    again(&planner, Trigger::Automatic, NOW - 10, "b");
    assert_eq!(host.rpc_runs(), 2);
}
