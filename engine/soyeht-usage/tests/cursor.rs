#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use soyeht_protocol::{UsageProvider, UsageSource, UsageState};
use soyeht_usage::{
    Trigger,
    host::{Cookie, CookieJar, FileRead, Platform, Secret, SecretRead},
};
use std::{path::Path, sync::Arc};
use support::{Call, FakeHost, HOME};

const NOW: u64 = 1_790_000_000;
const SUMMARY: &str = "https://cursor.com/api/usage-summary";

fn app_token() -> String {
    let claims = URL_SAFE_NO_PAD.encode(br#"{"sub":"auth0|user_fixture","exp":1890000000}"#);
    format!("eyJhbGciOiJIUzI1NiJ9.{claims}.signature")
}

fn summary() -> &'static [u8] {
    include_bytes!("fixtures/cursor-usage-summary.json")
}

fn secret_header(host: &FakeHost) -> Vec<String> {
    host.calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Http { secret_values, .. } => secret_values.first().cloned(),
            _ => None,
        })
        .collect()
}

#[test]
fn app_login_is_sent_as_the_session_cookie() {
    let mut host = FakeHost::new(Platform::MacOs).respond(SUMMARY, 200, summary());
    host.state_db = SecretRead::Found(Secret::new(app_token()));
    let host = Arc::new(host);
    let reading =
        support::read_once(&host, UsageProvider::Cursor, Trigger::Automatic, NOW, "now").reading;
    assert_eq!(reading.source, UsageSource::CursorAppLogin);
    let primary = reading.primary.unwrap();
    assert_eq!(primary.used, 0.62);
    assert_eq!(primary.resets_at, "2026-10-20T00:00:00Z");
    assert_eq!(
        secret_header(&host),
        vec![format!(
            "WorkosCursorSessionToken=user_fixture%3A%3A{}",
            app_token()
        )]
    );
    assert_eq!(
        host.calls()[0],
        Call::StateDb(
            Path::new(HOME)
                .join("Library/Application Support/Cursor/User/globalStorage/state.vscdb")
        )
    );
}

#[test]
fn rejected_app_login_falls_back_to_browser_cookies_on_macos() {
    let mut host = FakeHost::new(Platform::MacOs)
        .respond(SUMMARY, 401, b"{}")
        .respond(SUMMARY, 200, summary());
    host.state_db = SecretRead::Found(Secret::new(app_token()));
    host.cookies = vec![(
        "cursor.com".into(),
        CookieJar {
            cookies: vec![Cookie {
                name: "WorkosCursorSessionToken".into(),
                value: Secret::new("browser-session"),
            }],
        },
    )];
    let host = Arc::new(host);
    let reading =
        support::read_once(&host, UsageProvider::Cursor, Trigger::Automatic, NOW, "now").reading;
    assert_eq!(reading.source, UsageSource::CursorBrowserCookies);
    assert_eq!(
        secret_header(&host).last().unwrap(),
        "WorkosCursorSessionToken=browser-session"
    );
}

#[test]
fn linux_uses_the_xdg_app_login_and_never_a_browser() {
    let mut host = FakeHost::new(Platform::Linux);
    let config = std::env::temp_dir().join("xdg");
    host.env = vec![("XDG_CONFIG_HOME".into(), config.to_str().unwrap().into())];
    let host = Arc::new(host);
    let reading =
        support::read_once(&host, UsageProvider::Cursor, Trigger::Automatic, NOW, "now").reading;
    assert_eq!(reading.state, UsageState::LoginNeeded);
    assert_eq!(
        host.calls(),
        vec![Call::StateDb(
            config
                .join("Cursor")
                .join("User")
                .join("globalStorage")
                .join("state.vscdb")
        )]
    );
}

/// `cursor-agent`'s `auth.json` as it writes it (its `cli-credentials` file store).
fn cli_auth() -> &'static [u8] {
    include_bytes!("fixtures/cursor-cli-auth.json")
}

fn cli_reading(host: FakeHost) -> (Arc<FakeHost>, soyeht_usage::Reading) {
    let host = Arc::new(host);
    let reading =
        support::read_once(&host, UsageProvider::Cursor, Trigger::Automatic, NOW, "now").reading;
    (host, reading)
}

#[test]
fn the_command_line_login_in_the_macos_keychain_is_sent_as_the_session_cookie() {
    let mut host = FakeHost::new(Platform::MacOs).respond(SUMMARY, 200, summary());
    host.keychain = SecretRead::Found(Secret::new(app_token()));
    let (host, reading) = cli_reading(host);
    assert_eq!(reading.source, UsageSource::CursorCliLogin);
    assert_eq!(reading.primary.unwrap().used, 0.62);
    assert!(
        host.calls()
            .contains(&Call::Keychain("cursor-access-token".into()))
    );
    assert_eq!(
        secret_header(&host),
        vec![format!(
            "WorkosCursorSessionToken=user_fixture%3A%3A{}",
            app_token()
        )]
    );
    // The login answered: no browser is opened.
    assert!(
        !host
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Cookies(_)))
    );
}

#[test]
fn linux_reads_the_command_line_login_from_its_xdg_auth_file() {
    let config = std::env::temp_dir().join("xdg");
    let mut host = FakeHost::new(Platform::Linux).respond(SUMMARY, 200, summary());
    host.env = vec![("XDG_CONFIG_HOME".into(), config.to_str().unwrap().into())];
    host.files = vec![(
        config.join("cursor/auth.json"),
        FileRead::Bytes(cli_auth().to_vec()),
    )];
    let (host, reading) = cli_reading(host);
    assert_eq!(reading.source, UsageSource::CursorCliLogin);
    assert_eq!(
        secret_header(&host),
        vec![format!(
            "WorkosCursorSessionToken=user_fixture%3A%3A{}",
            app_token()
        )]
    );
}

#[test]
fn linux_without_xdg_reads_the_auth_file_under_dot_config() {
    let mut host = FakeHost::new(Platform::Linux).respond(SUMMARY, 200, summary());
    host.files = vec![(
        Path::new(HOME).join(".config/cursor/auth.json"),
        FileRead::Bytes(cli_auth().to_vec()),
    )];
    assert_eq!(cli_reading(host).1.source, UsageSource::CursorCliLogin);
}

#[test]
fn windows_reads_the_command_line_login_from_appdata() {
    let appdata = std::env::temp_dir().join("roaming");
    let mut host = FakeHost::new(Platform::Windows).respond(SUMMARY, 200, summary());
    host.env = vec![("APPDATA".into(), appdata.to_str().unwrap().into())];
    host.files = vec![(
        appdata.join("Cursor/auth.json"),
        FileRead::Bytes(cli_auth().to_vec()),
    )];
    assert_eq!(cli_reading(host).1.source, UsageSource::CursorCliLogin);
}

#[test]
fn an_expired_command_line_login_falls_back_and_never_reaches_the_endpoint() {
    let claims = URL_SAFE_NO_PAD.encode(br#"{"sub":"auth0|user_fixture","exp":1700000000}"#);
    let mut host = FakeHost::new(Platform::MacOs);
    host.keychain = SecretRead::Found(Secret::new(format!("h.{claims}.s")));
    let (host, reading) = cli_reading(host);
    assert_eq!(reading.state, UsageState::LoginNeeded);
    assert!(secret_header(&host).is_empty());
}

#[test]
fn browsers_the_system_refuses_read_as_no_access_and_not_as_sign_in() {
    let mut host = FakeHost::new(Platform::MacOs);
    host.cookies_denied = true;
    let (_, reading) = cli_reading(host);
    assert_eq!(reading.state, UsageState::NoAccess);
    assert_eq!(
        reading.unavailable_reason,
        Some(soyeht_protocol::UsageUnavailableReason::NoAccess)
    );
}
