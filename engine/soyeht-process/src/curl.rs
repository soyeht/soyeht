//! One HTTP request through `curl`, run by the bounded runner: the one place that builds a `curl`
//! command line, so every caller gets the same guarantees.
//!
//! - **The system's `curl`, started with `--disable`** as its first argument, so no `.curlrc` of
//!   the person (a `proxy`, an `insecure`, a `location`) changes what a request does, and with
//!   `--globoff`, so `{a,b}` or `[1-9]` in an address is never expanded into several requests.
//! - **Credentials stay off the command line.** Headers, form fields and the body go in the
//!   configuration `curl` reads on standard input; only the address (which holds no secret) is an
//!   argument.
//! - **No redirect is followed** unless the caller asks, and then only as many as it names.
//! - A [`Secret`](soyeht_platform::secret::Secret) never prints.

use crate::{Error, Limits, run_with_input};
use soyeht_platform::secret::Secret;
use std::{
    fmt,
    path::{Path, PathBuf},
    time::Duration,
};

const STATUS_MARKER: &[u8] = b"\nSOYEHT_STATUS:";
const STATUS_PREFIX: &str = "SOYEHT_STATUS:";
const RETRY_PREFIX: &str = "SOYEHT_RETRY:";
const WRITE_OUT: &str = "\nSOYEHT_STATUS:%{http_code}\nSOYEHT_RETRY:%header{retry-after}\n";
const CONNECT_SECONDS: &str = "10";
const STALL_SPEED_BYTES: &str = "1024";
const STALL_SECONDS: &str = "30";
/// A request to this computer never goes through a proxy that the environment names (`http_proxy`):
/// a recording or a key sent to a server on the loopback would otherwise leave the machine. `curl`
/// reads `--noproxy` instead of the person's own `NO_PROXY`, so it is given only to a request whose
/// host is the loopback, and every other request keeps the environment's rules. For that host it is
/// `*`: any address in 127.0.0.0/8 is the loopback, which a list of names would not say.
const NO_PROXY_FOR_LOOPBACK: &str = "*";

/// Whether `host` (as `host_of` gives it) is this computer, however it is written: `localhost` and
/// its subdomains, with or without the dot that ends a name, any address of 127.0.0.0/8 (also
/// as `curl` reads a short one, `127.1`), `::1` in any spelling, the same behind `::ffff:`, and an
/// address with a zone.
fn is_loopback(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let host = host.split('%').next().unwrap_or_default();
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    if let Ok(address) = host.parse::<std::net::IpAddr>() {
        return match address {
            std::net::IpAddr::V4(address) => address.is_loopback(),
            std::net::IpAddr::V6(address) => {
                address.is_loopback()
                    || address
                        .to_ipv4_mapped()
                        .is_some_and(|mapped| mapped.is_loopback())
            }
        };
    }
    short_ipv4(host).is_some_and(|first| first == 127)
}

/// The first byte of an address written as `curl` (and `inet_aton`) read it: one to four numbers,
/// in decimal, octal (`0` first) or hexadecimal (`0x`), the last of which fills the bytes left.
fn short_ipv4(host: &str) -> Option<u8> {
    let parts: Vec<u64> = host
        .split('.')
        .map(|part| match part.strip_prefix("0x") {
            Some(hex) => u64::from_str_radix(hex, 16).ok(),
            None if part.len() > 1 && part.starts_with('0') => u64::from_str_radix(part, 8).ok(),
            None => part.parse().ok(),
        })
        .collect::<Option<_>>()?;
    let (last, leading) = parts.split_last()?;
    if parts.len() > 4 || leading.iter().any(|part| *part > 0xff) {
        return None;
    }
    let room = 8 * (5 - parts.len() as u32);
    if room < 32 && *last >> room != 0 {
        return None;
    }
    let first = leading.first().copied().unwrap_or(*last >> 24);
    u8::try_from(first).ok()
}

/// The host of an `http` or `https` address, without its user, its port or the brackets of an
/// address in IPv6.
fn host_of(url: &str) -> &str {
    let after = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = after.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    match authority.strip_prefix('[') {
        Some(inside) => inside.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    }
}
/// How long past the request's own limit the runner waits before it kills `curl`.
const KILL_GRACE: Duration = Duration::from_secs(5);
/// What `curl` prints after the body (the status line and the `Retry-After` value): room the
/// output limit gives it, so the limit a caller names is the limit of the body.
const TRAILER_BYTES: usize = 1024;

/// The `curl` the system ships, never one found on a search path a program of the person's could
/// have changed: on Unix the first of the system's own locations that exists (the last is a NixOS
/// machine's system profile, which keeps nothing in `/usr/bin`); on Windows `curl.exe` of the
/// system folder.
#[cfg(unix)]
pub fn system_program() -> PathBuf {
    const LOCATIONS: [&str; 3] = [
        "/usr/bin/curl",
        "/bin/curl",
        "/run/current-system/sw/bin/curl",
    ];
    LOCATIONS
        .iter()
        .map(Path::new)
        .find(|path| path.exists())
        .unwrap_or(Path::new(LOCATIONS[0]))
        .to_path_buf()
}

#[cfg(windows)]
pub fn system_program() -> PathBuf {
    if let Some(root) = std::env::var_os("SystemRoot").filter(|value| !value.is_empty()) {
        let candidate = PathBuf::from(root).join("System32").join("curl.exe");
        if candidate.is_absolute() && candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from("curl.exe")
}

/// A value that cannot be written into a request, with a fixed reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Invalid(pub &'static str);

impl fmt::Display for Invalid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

/// Why a request got no answer.
#[derive(Debug)]
pub enum SendError {
    /// `curl` did not start, did not finish within its deadline or wrote too much.
    Run(Error),
    /// `curl` exited with this code (28 is its own timeout).
    Exit(Option<i32>),
    /// `curl` finished but its output has no status.
    Malformed,
}

/// What came back.
#[derive(Debug)]
pub struct Response {
    pub status: u16,
    /// The `Retry-After` header as the service wrote it.
    pub retry_after: Option<String>,
    pub body: Vec<u8>,
}

/// One request being built.
pub struct Request {
    url: String,
    config: Vec<u8>,
    https_only: bool,
    redirects: u32,
    end_when_stalled: bool,
}

impl Request {
    /// A request to `url`, an `http` or `https` address with no whitespace or control character.
    pub fn new(url: &str) -> Result<Self, Invalid> {
        let scheme = url.starts_with("https://") || url.starts_with("http://");
        if !scheme || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(Invalid("an address that is not http or https"));
        }
        Ok(Self {
            url: url.to_owned(),
            config: Vec::new(),
            https_only: false,
            redirects: 0,
            end_when_stalled: false,
        })
    }

    /// Refuses an `http` address, and an `http` redirect.
    pub fn https_only(mut self) -> Self {
        self.https_only = true;
        self
    }

    /// Follows at most `limit` redirects (none by default).
    pub fn follow_redirects(mut self, limit: u32) -> Self {
        self.redirects = limit;
        self
    }

    /// Ends the transfer if it stays under 1 KiB/s for 30 seconds.
    pub fn ends_when_stalled(mut self) -> Self {
        self.end_when_stalled = true;
        self
    }

    /// One `name = "value"` line, escaped as `curl` reads its configuration.
    fn line(&mut self, name: &str, value: &str) -> Result<(), Invalid> {
        let mut text = String::with_capacity(name.len() + value.len() + 8);
        text.push_str(name);
        text.push_str(" = \"");
        for character in value.chars() {
            match character {
                '\\' => text.push_str("\\\\"),
                '"' => text.push_str("\\\""),
                '\n' => text.push_str("\\n"),
                '\r' => text.push_str("\\r"),
                '\t' => text.push_str("\\t"),
                other if other.is_control() => return Err(Invalid("a control character")),
                other => text.push(other),
            }
        }
        text.push_str("\"\n");
        self.config.extend_from_slice(text.as_bytes());
        Ok(())
    }

    /// A header line. `curl` reads `\n`, `\r` and `\t` inside a configuration value as the
    /// characters, so a value that holds any control character could end one header and start
    /// another: it is refused, not escaped. `secret` says the value is a credential, which is
    /// held to the stricter rule of a header that never needs escaping.
    fn named_header(mut self, name: &str, value: &str, secret: bool) -> Result<Self, Invalid> {
        let plain =
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        let safe = !value.is_empty()
            && !value.chars().any(char::is_control)
            && (!secret
                || value
                    .bytes()
                    .all(|b| (b.is_ascii_graphic() || b == b' ') && !matches!(b, b'"' | b'\\')));
        if !plain || !safe {
            return Err(Invalid(
                "a header with no name, no value or a value that is not safe",
            ));
        }
        self.line("header", &format!("{name}: {value}"))?;
        Ok(self)
    }

    /// A header that holds no credential.
    pub fn header(self, name: &str, value: &str) -> Result<Self, Invalid> {
        self.named_header(name, value, false)
    }

    /// A header that carries a credential: printable ASCII with blanks allowed, no quote or backslash.
    pub fn secret_header(self, name: &str, value: &Secret) -> Result<Self, Invalid> {
        self.named_header(name, value.expose(), true)
    }

    /// `Authorization: Bearer <key>`.
    pub fn bearer(self, key: &Secret) -> Result<Self, Invalid> {
        self.named_header("Authorization", &format!("Bearer {}", key.expose()), true)
    }

    /// A text field of a multipart form; its value is never read as a file name.
    pub fn form_text(mut self, name: &str, value: &str) -> Result<Self, Invalid> {
        self.line("form-string", &format!("{name}={value}"))?;
        Ok(self)
    }

    /// A file as a field of a multipart form, shown to the receiver as `as_name`. The path goes
    /// through two readings, the form's (which takes `\` and `"` inside quotes as escapes) and the
    /// configuration's, so each is escaped for its own.
    pub fn form_file(
        mut self,
        name: &str,
        file: &Path,
        as_name: &str,
        content_type: &str,
    ) -> Result<Self, Invalid> {
        let quoted = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
        let path = file.to_str().ok_or(Invalid("a path that is not text"))?;
        self.line(
            "form",
            &format!(
                "{name}=@\"{}\";filename=\"{}\";type={content_type}",
                quoted(path),
                quoted(as_name)
            ),
        )?;
        Ok(self)
    }

    /// A JSON body. `curl` reads a value that starts with `@` as a file to send, so a body that
    /// does is refused.
    pub fn json_body(mut self, body: &str) -> Result<Self, Invalid> {
        if body.starts_with('@') {
            return Err(Invalid("a body that starts with @"));
        }
        self.line("header", "Content-Type: application/json")?;
        self.line("data-binary", body)?;
        Ok(self)
    }

    /// The command line: `--disable` first, the address last.
    fn arguments(&self, timeout: Duration) -> Vec<String> {
        let protocols = if self.https_only {
            "=https"
        } else {
            "=http,https"
        };
        let mut arguments = [
            "--disable",
            "--config",
            "-",
            "--silent",
            "--globoff",
            "--connect-timeout",
            CONNECT_SECONDS,
            "--proto",
            protocols,
            "--proto-redir",
            protocols,
            "--max-redirs",
        ]
        .map(str::to_owned)
        .to_vec();
        arguments.push(self.redirects.to_string());
        if is_loopback(host_of(&self.url)) {
            arguments.extend(["--noproxy".to_owned(), NO_PROXY_FOR_LOOPBACK.to_owned()]);
        }
        if self.redirects > 0 {
            arguments.push("--location".to_owned());
        }
        if self.end_when_stalled {
            arguments.extend([
                "--speed-limit".to_owned(),
                STALL_SPEED_BYTES.to_owned(),
                "--speed-time".to_owned(),
                STALL_SECONDS.to_owned(),
            ]);
        }
        arguments.extend([
            "--max-time".to_owned(),
            timeout.as_secs().max(1).to_string(),
            "--write-out".to_owned(),
            WRITE_OUT.to_owned(),
            self.url.clone(),
        ]);
        arguments
    }

    /// Sends the request with `program` and waits at most `timeout`, keeping at most `max_bytes` of
    /// the answer.
    pub fn send(
        self,
        program: &Path,
        timeout: Duration,
        max_bytes: usize,
    ) -> Result<Response, SendError> {
        let mut command = std::process::Command::new(program);
        command.args(self.arguments(timeout));
        let limits = Limits::new(
            timeout + KILL_GRACE,
            max_bytes.saturating_add(TRAILER_BYTES),
        );
        let output = run_with_input(command, self.config, limits).map_err(SendError::Run)?;
        if output.status.code() != Some(0) {
            return Err(SendError::Exit(output.status.code()));
        }
        let response = parse(output.stdout)?;
        if response.body.len() > max_bytes {
            return Err(SendError::Run(crate::Error::OutputTooLarge {
                program: program.display().to_string(),
            }));
        }
        Ok(response)
    }
}

fn parse(mut output: Vec<u8>) -> Result<Response, SendError> {
    let at = output
        .windows(STATUS_MARKER.len())
        .rposition(|window| window == STATUS_MARKER)
        .ok_or(SendError::Malformed)?;
    let trailer = String::from_utf8_lossy(&output.split_off(at + 1)).into_owned();
    output.truncate(at);
    let field = |prefix: &str| {
        trailer
            .lines()
            .find_map(|line| line.strip_prefix(prefix).map(str::trim))
            .filter(|value| !value.is_empty())
    };
    match field(STATUS_PREFIX).and_then(|value| value.parse::<u16>().ok()) {
        Some(0) | None => Err(SendError::Malformed),
        Some(status) => Ok(Response {
            status,
            retry_after: field(RETRY_PREFIX).map(str::to_owned),
            body: output,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(request: &Request) -> String {
        String::from_utf8(request.config.clone()).unwrap()
    }

    fn request() -> Request {
        Request::new("https://example.test/a").unwrap()
    }

    #[test]
    fn the_command_line_disables_the_rc_file_first_and_holds_no_value_of_the_caller() {
        let key = Secret::new("sk-secret");
        let request = request()
            .bearer(&key)
            .unwrap()
            .form_text("prompt", "say hi")
            .unwrap()
            .json_body("{\"a\":1}")
            .unwrap();
        let arguments = request.arguments(Duration::from_secs(30));
        assert_eq!(arguments[0], "--disable");
        assert!(arguments.contains(&"--globoff".to_owned()));
        assert_eq!(
            arguments.last().map(String::as_str),
            Some("https://example.test/a")
        );
        let joined = arguments.join(" ");
        for hidden in ["sk-secret", "say hi", "Bearer", "\"a\""] {
            assert!(!joined.contains(hidden), "{hidden}");
        }
        assert!(text(&request).contains("Authorization: Bearer sk-secret"));
    }

    #[test]
    fn a_redirect_is_followed_only_when_asked_and_never_to_http_from_an_https_only_request() {
        let none = request().https_only().arguments(Duration::from_secs(5));
        let at = none.iter().position(|a| a == "--max-redirs").unwrap();
        assert_eq!(none[at + 1], "0");
        assert!(!none.contains(&"--location".to_owned()));
        assert!(none.contains(&"=https".to_owned()));
        let some = request()
            .follow_redirects(3)
            .arguments(Duration::from_secs(5));
        assert!(some.contains(&"--location".to_owned()));
    }

    #[test]
    fn a_transfer_ends_when_stalled_only_when_asked() {
        let plain = request().arguments(Duration::from_secs(5));
        assert!(!plain.contains(&"--speed-limit".to_owned()));
        assert!(!plain.contains(&"--speed-time".to_owned()));
        let stalled = request()
            .ends_when_stalled()
            .arguments(Duration::from_secs(5));
        let limit = stalled.iter().position(|a| a == "--speed-limit").unwrap();
        let time = stalled.iter().position(|a| a == "--speed-time").unwrap();
        assert_eq!(stalled[limit + 1], "1024");
        assert_eq!(stalled[time + 1], "30");
    }

    #[test]
    fn an_address_that_is_not_http_or_holds_whitespace_is_refused() {
        for bad in [
            "ftp://x",
            "-o /etc/passwd",
            "https://a b",
            "https://a\nb",
            "",
        ] {
            assert!(Request::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_value_is_escaped_the_way_curl_reads_its_configuration() {
        let request = request()
            .form_text("prompt", "say \"hi\"\\\nnew line\ttab")
            .unwrap();
        assert!(text(&request).contains(r#"form-string = "prompt=say \"hi\"\\\nnew line\ttab""#));
    }

    #[test]
    fn a_control_character_cannot_start_a_new_option() {
        assert!(request().form_text("prompt", "x\u{0}\u{1b}[0m").is_err());
    }

    #[test]
    fn a_header_value_with_a_control_character_is_refused_not_escaped() {
        for bad in ["a\nX-Injected: yes", "a\rb", "a\tb", "a\u{0}b"] {
            assert!(request().header("X-A", bad).is_err(), "{bad:?}");
            assert!(
                request().secret_header("X-A", &Secret::new(bad)).is_err(),
                "{bad:?}"
            );
        }
        assert!(request().header("X: y", "v").is_err());
        assert!(request().header("", "v").is_err());
        assert!(request().header("X-A", "").is_err());
        assert!(request().header("X-A", "a b").is_ok());
    }

    #[test]
    fn a_credential_header_keeps_the_strict_rule_and_a_bearer_follows_it() {
        for bad in ["a\"b", "a\\b", "caf\u{e9}"] {
            assert!(
                request()
                    .secret_header("Cookie", &Secret::new(bad))
                    .is_err(),
                "{bad:?}"
            );
            assert!(request().bearer(&Secret::new(bad)).is_err(), "{bad:?}");
        }
        assert!(
            request()
                .secret_header("Cookie", &Secret::new("a=b; c=d"))
                .is_ok()
        );
    }

    #[test]
    fn a_json_body_that_starts_with_an_at_sign_is_refused() {
        assert!(request().json_body("@/etc/passwd").is_err());
        assert!(request().json_body("{\"a\":1}").is_ok());
    }

    #[test]
    fn a_path_is_escaped_for_the_form_and_then_for_the_configuration() {
        let unc = request()
            .form_file(
                "image",
                Path::new(r"\\server\share\face.png"),
                "a.png",
                "image/png",
            )
            .unwrap();
        // `\\server` for the form is `\\\\server` for the configuration.
        assert!(text(&unc).contains(r#"image=@\"\\\\\\\\server\\\\share\\\\face.png\""#));
        let quote = request()
            .form_file("image", Path::new("we\"ird;name.png"), "a.png", "image/png")
            .unwrap();
        assert!(text(&quote).contains(r#"@\"we\\\"ird;name.png\""#));
    }

    #[test]
    fn the_status_marker_ends_the_body_even_when_the_body_holds_one() {
        let parsed = parse(b"{\"a\":1}\nSOYEHT_STATUS:200\nSOYEHT_RETRY:7\n".to_vec()).unwrap();
        assert_eq!(
            (parsed.status, parsed.body.as_slice()),
            (200, &b"{\"a\":1}"[..])
        );
        assert_eq!(parsed.retry_after.as_deref(), Some("7"));
        assert!(matches!(
            parse(b"no marker".to_vec()),
            Err(SendError::Malformed)
        ));
        assert!(matches!(
            parse(b"\nSOYEHT_STATUS:000\n".to_vec()),
            Err(SendError::Malformed)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn the_limit_a_caller_names_is_the_limit_of_the_body_not_of_the_body_and_the_status_line() {
        use std::os::unix::fs::PermissionsExt;
        let folder = std::env::temp_dir().join(format!("soyeht-curl-limit-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("fake-curl");
        std::fs::write(
            &program,
            "#!/bin/sh\nprintf 'twelve bytes'\nprintf '\\nSOYEHT_STATUS:200\\nSOYEHT_RETRY:\\n'\n",
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let send = |limit| request().send(&program, Duration::from_secs(5), limit);
        assert_eq!(send(12).map(|r| r.body.len()).ok(), Some(12));
        assert!(matches!(
            send(11),
            Err(SendError::Run(crate::Error::OutputTooLarge { .. }))
        ));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_proxy_is_refused_for_the_loopback_alone_and_the_environments_no_proxy_is_kept_for_the_rest()
     {
        let noproxy = |url: &str| {
            let arguments = Request::new(url).unwrap().arguments(Duration::from_secs(5));
            arguments
                .iter()
                .position(|a| a == "--noproxy")
                .map(|at| arguments[at + 1].clone())
        };
        for url in [
            "http://localhost:8880/v1",
            "http://LOCALHOST/x",
            "http://localhost./x",
            "http://speech.localhost/x",
            "http://127.0.0.1/x",
            "http://127.1/x",
            "http://127.255.0.9:1/x",
            "http://0x7f.0.0.1/x",
            "http://2130706433/x",
            "http://[::1]:80/x",
            "http://[0:0:0:0:0:0:0:1]/x",
            "http://[::ffff:127.0.0.1]/x",
            "http://[::1%25lo]/x",
            "https://user@127.0.0.1:1/x",
        ] {
            assert_eq!(noproxy(url).as_deref(), Some("*"), "{url}");
        }
        // `--noproxy` replaces the person's `NO_PROXY`, so no other request gets it.
        for url in [
            "https://example.test/a",
            "http://192.168.1.20:8880/v1",
            "http://localhost.example.com/x",
            "https://example.test/localhost",
            "http://128.0.0.1/x",
            "http://[::2]/x",
            "http://[::ffff:10.0.0.1]/x",
            "http://1.2.3.4.5/x",
            "http://0.0.0.0/x",
        ] {
            assert_eq!(noproxy(url), None, "{url}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_system_program_prefers_system32_curl_when_present() {
        let program = system_program();
        assert!(
            program.ends_with("System32/curl.exe") || program == Path::new("curl.exe"),
            "{program:?}"
        );
    }
}
