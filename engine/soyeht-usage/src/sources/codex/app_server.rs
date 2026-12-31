//! A disposable `codex app-server` asked for `account/rateLimits/read`
//! (CodexBar `CodexCLIUsageStrategy`, `UsageFetcher.loadLatestCLIAccountSnapshot`).
//!
//! The rate limits are read only after `account/read` with `refreshToken`: this source is
//! reached when the login file holds a token the usage endpoint refuses or is about to refuse,
//! and the app server refreshes that token itself only when asked. Reading the limits first
//! gets "token expired" and the child is gone before it refreshes anything.

use super::super::{Attempt, Failure, ReadContext, Source};
use crate::host::{Host, RpcCall, RpcRequest, RpcRun};
use serde_json::json;
use soyeht_protocol::UsageSource;
use std::time::Duration;

pub(crate) const PROGRAM: &str = "codex";
pub(crate) const ARGS: [&str; 5] = ["-s", "read-only", "-a", "never", "app-server"];
const TIMEOUT: Duration = Duration::from_secs(15);
/// CodexBar pauses background app-server launches for 30 minutes after one fails to start.
const LAUNCH_FAILURE_COOLDOWN_SEC: u64 = 30 * 60;

pub(crate) struct AppServerSource;

impl Source for AppServerSource {
    fn id(&self) -> UsageSource {
        UsageSource::CodexAppServer
    }

    fn automatic_cooldown_sec(&self, failure: &Failure) -> Option<u64> {
        match failure {
            Failure::ToolNotFound | Failure::Failed => Some(LAUNCH_FAILURE_COOLDOWN_SEC),
            other => super::super::default_cooldown_sec(other),
        }
    }

    fn read(&self, host: &dyn Host, _context: ReadContext) -> Attempt {
        let request = RpcRequest {
            program: PROGRAM.into(),
            args: ARGS.iter().map(|arg| (*arg).to_owned()).collect(),
            calls: vec![
                RpcCall {
                    method: "initialize".into(),
                    params: json!({"clientInfo": {"name": "soyeht", "version": env!("CARGO_PKG_VERSION")}}),
                    id: Some(1),
                },
                RpcCall {
                    method: "initialized".into(),
                    params: json!({}),
                    id: None,
                },
                RpcCall {
                    method: "account/read".into(),
                    params: json!({"refreshToken": true}),
                    id: Some(2),
                },
                RpcCall {
                    method: "account/rateLimits/read".into(),
                    params: json!({}),
                    id: Some(3),
                },
            ],
            timeout: TIMEOUT,
        };
        match host.json_rpc(&request) {
            // The last result is the rate limits; an error about authentication means the user
            // must sign in. The refresh before it may also report that no login is present.
            RpcRun::Results(results) => {
                let login_needed = || results.get(1).is_some_and(account_needs_login);
                match results.last() {
                    Some(Ok(limits)) if !limits.is_null() => super::parse_rate_limits(limits)
                        .map_err(|failure| {
                            if login_needed() {
                                Failure::LoginNeeded
                            } else {
                                failure
                            }
                        }),
                    Some(Err(message)) if is_auth_error(message) => Err(Failure::LoginNeeded),
                    _ if login_needed() => Err(Failure::LoginNeeded),
                    _ => Err(Failure::Failed),
                }
            }
            RpcRun::ToolNotFound => Err(Failure::ToolNotFound),
            RpcRun::Failed => Err(Failure::Failed),
        }
    }
}

fn is_auth_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "not logged in",
        "login required",
        "log in again",
        "please log in",
        "sign in",
        "signed out",
        "authentication required",
        "not authenticated",
        "unauthenticated",
        // Both spellings.
        "unauthori",
        "token expired",
        "expired token",
        "refresh token",
        "invalid_grant",
        "re-authenticate",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
}

fn account_needs_login(reply: &Result<serde_json::Value, String>) -> bool {
    match reply {
        Ok(value) => value["account"].is_null() && value["requiresOpenaiAuth"] == true,
        Err(message) => is_auth_error(message),
    }
}
