#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use soyeht_protocol::{UsageProvider, UsageSource, UsageState, UsageUnavailableReason};
use soyeht_usage::{
    Trigger,
    host::{Cookie, CookieJar, FileRead, Platform, Secret, SecretRead},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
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
fn a_summary_with_no_usage_figure_is_no_reading_and_not_zero() {
    let mut host = FakeHost::new(Platform::MacOs).respond(
        SUMMARY,
        200,
        br#"{"billingCycleEnd":"2026-10-20T00:00:00.000Z","individualUsage":{"plan":{"enabled":true}}}"#,
    );
    host.state_db = SecretRead::Found(Secret::new(app_token()));
    let (_, reading) = reading_from(host);
    assert_eq!(reading.state, UsageState::Unavailable);
    assert_eq!(
        reading.unavailable_reason,
        Some(UsageUnavailableReason::NoData)
    );
    assert!(reading.primary.is_none(), "{reading:?}");
}

#[test]
fn a_limit_with_nothing_used_is_zero_percent() {
    let mut host = FakeHost::new(Platform::MacOs).respond(
        SUMMARY,
        200,
        br#"{"individualUsage":{"plan":{"used":0,"limit":500}}}"#,
    );
    host.state_db = SecretRead::Found(Secret::new(app_token()));
    let (_, reading) = reading_from(host);
    assert_eq!(reading.state, UsageState::Ok);
    assert_eq!(reading.primary.unwrap().used, 0.0);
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

/// A host that answers the usage summary and keeps the command line's `auth.json` at `path`.
fn with_auth_file(platform: Platform, path: PathBuf) -> FakeHost {
    let mut host = FakeHost::new(platform).respond(SUMMARY, 200, summary());
    host.files = vec![(path, FileRead::Bytes(cli_auth().to_vec()))];
    host
}

/// Whether the fixture login was sent as the session cookie, and only it.
fn sent_the_fixture_login(host: &FakeHost) -> bool {
    secret_header(host)
        == vec![format!(
            "WorkosCursorSessionToken=user_fixture%3A%3A{}",
            app_token()
        )]
}

fn reading_from(host: FakeHost) -> (Arc<FakeHost>, soyeht_usage::Reading) {
    let host = Arc::new(host);
    let reading =
        support::read_once(&host, UsageProvider::Cursor, Trigger::Automatic, NOW, "now").reading;
    (host, reading)
}

#[test]
fn the_command_line_login_in_the_macos_keychain_is_sent_as_the_session_cookie() {
    let mut host = FakeHost::new(Platform::MacOs).respond(SUMMARY, 200, summary());
    host.keychain = SecretRead::Found(Secret::new(app_token()));
    let (host, reading) = reading_from(host);
    assert_eq!(reading.source, UsageSource::CursorCliLogin);
    assert_eq!(reading.primary.unwrap().used, 0.62);
    assert!(host.calls().contains(&Call::Keychain(
        "cursor-access-token".into(),
        Some("cursor-user".into())
    )));
    assert!(sent_the_fixture_login(&host));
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
    let mut host = with_auth_file(Platform::Linux, config.join("cursor/auth.json"));
    host.env = vec![("XDG_CONFIG_HOME".into(), config.to_str().unwrap().into())];
    let (host, reading) = reading_from(host);
    assert_eq!(reading.source, UsageSource::CursorCliLogin);
    assert!(sent_the_fixture_login(&host));
}

#[test]
fn linux_without_xdg_reads_the_auth_file_under_dot_config() {
    let host = with_auth_file(
        Platform::Linux,
        Path::new(HOME).join(".config/cursor/auth.json"),
    );
    assert_eq!(reading_from(host).1.source, UsageSource::CursorCliLogin);
}

#[test]
fn windows_reads_the_command_line_login_from_appdata() {
    let appdata = std::env::temp_dir().join("roaming");
    let mut host = with_auth_file(Platform::Windows, appdata.join("Cursor/auth.json"));
    host.env = vec![("APPDATA".into(), appdata.to_str().unwrap().into())];
    assert_eq!(reading_from(host).1.source, UsageSource::CursorCliLogin);
}

#[test]
fn an_expired_command_line_login_falls_back_and_never_reaches_the_endpoint() {
    let claims = URL_SAFE_NO_PAD.encode(br#"{"sub":"auth0|user_fixture","exp":1700000000}"#);
    let mut host = FakeHost::new(Platform::MacOs);
    host.keychain = SecretRead::Found(Secret::new(format!("h.{claims}.s")));
    let (host, reading) = reading_from(host);
    assert_eq!(reading.state, UsageState::LoginNeeded);
    assert!(secret_header(&host).is_empty());
}

#[test]
fn browsers_the_system_refuses_read_as_no_access_and_not_as_sign_in() {
    let mut host = FakeHost::new(Platform::MacOs);
    host.cookies_denied = true;
    let (host, reading) = reading_from(host);
    assert_eq!(reading.state, UsageState::NoAccess);
    assert_eq!(
        reading.unavailable_reason,
        Some(soyeht_protocol::UsageUnavailableReason::NoAccess)
    );
    let cookie_calls: Vec<_> = host
        .calls()
        .into_iter()
        .filter(|call| matches!(call, Call::Cookies(_)))
        .collect();
    assert_eq!(
        cookie_calls,
        vec![Call::Cookies(vec!["cursor.com".into(), "cursor.sh".into()])]
    );
}

#[test]
fn a_refused_keychain_item_with_no_file_is_no_access() {
    let mut host = FakeHost::new(Platform::MacOs);
    host.keychain = SecretRead::Denied;
    let (host, reading) = reading_from(host);
    assert_eq!(reading.state, UsageState::NoAccess);
    assert_eq!(reading.source, UsageSource::CursorCliLogin);
    assert!(secret_header(&host).is_empty());
}

/// The macOS file store answers whatever the keychain would say, and the keychain is never
/// asked: an item another program owns cannot prompt while the file works.
#[test]
fn the_macos_file_store_is_read_first_and_never_asks_the_keychain() {
    for keychain in [SecretRead::Missing, SecretRead::Denied] {
        let mut host = with_auth_file(Platform::MacOs, Path::new(HOME).join(".cursor/auth.json"));
        host.keychain = keychain;
        let (host, reading) = reading_from(host);
        assert_eq!(reading.source, UsageSource::CursorCliLogin);
        assert!(sent_the_fixture_login(&host));
        assert!(
            !host
                .calls()
                .iter()
                .any(|call| matches!(call, Call::Keychain(..)))
        );
    }
}

#[test]
fn unsafe_browser_cookies_are_omitted_and_unusable_session_profiles_are_skipped() {
    let cookie = |name: &str, value: &str| Cookie {
        name: name.into(),
        value: Secret::new(value),
    };
    let jar = |cookies| ("cursor.com".into(), CookieJar { cookies });
    let mut host = FakeHost::new(Platform::MacOs).respond(SUMMARY, 200, summary());
    host.cookies = vec![
        jar(vec![cookie("WorkosCursorSessionToken", "\"quoted-token\"")]),
        jar(vec![
            cookie("WorkosCursorSessionToken", "usable-session"),
            cookie("quoted", "\"v\""),
            cookie("escaped", r"a\b"),
            cookie("non_ascii", "caf\u{e9}"),
        ]),
    ];
    let (host, reading) = reading_from(host);
    assert_eq!(reading.state, UsageState::Ok);
    assert_eq!(reading.source, UsageSource::CursorBrowserCookies);
    assert_eq!(
        secret_header(&host),
        vec!["WorkosCursorSessionToken=usable-session".to_owned()]
    );
}

#[test]
fn an_auth_file_without_an_access_token_is_signed_out() {
    let mut host = FakeHost::new(Platform::Linux);
    host.files = vec![(
        Path::new(HOME).join(".config/cursor/auth.json"),
        FileRead::Bytes(br#"{"refreshToken":"fixture-refresh-token"}"#.to_vec()),
    )];
    let (host, reading) = reading_from(host);
    assert_eq!(reading.state, UsageState::LoginNeeded);
    assert!(secret_header(&host).is_empty());
}
