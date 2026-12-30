use super::*;

fn redactor() -> Redactor {
    Redactor::new(
        Some(Path::new("/Users/dana.example")),
        Some("dana.example"),
        Some("Danas-Studio.local"),
    )
}

/// Every `leaked` must be gone from the redaction of `line`.
fn assert_gone(redactor: &Redactor, line: &str, leaked: &[&str]) -> String {
    let clean = redactor.redact(line);
    for text in leaked {
        assert!(!clean.contains(text), "{text} leaked from {line}: {clean}");
    }
    clean
}

#[test]
fn a_log_line_loses_its_home_path_and_its_token() {
    let line = r#"{"event":"store.open_failed","path":"/Users/dana.example/Library/Work Files/db.sqlite","token":"s3cr3tValue","note":"sk-9fA2kLm4Qz7Xw1Rt8Yb3Nc5Vd6"}"#;
    let clean = assert_gone(
        &redactor(),
        line,
        &[
            "dana.example",
            "/Users",
            "Work Files",
            "s3cr3tValue",
            "sk-9fA2kLm4Qz7Xw1Rt8Yb3Nc5Vd6",
        ],
    );
    assert!(clean.contains(r#""event":"store.open_failed""#), "{clean}");
}

#[test]
fn the_name_of_an_event_and_of_a_failure_kind_stay() {
    for line in [
        r#"{"event":"engine.reconnect_attempts_exhausted","kind":"ConnectionRefused","n":"3"}"#,
        r#"{"event":"x","kind":"SomeVeryLongFailureKindNameOfTheEngine"}"#,
        "12:34:56 the engine started in 3.2 s",
        "version 0.1.0 of the engine",
    ] {
        assert_eq!(redactor().redact(line), line);
    }
}

#[test]
fn paths_of_every_system_are_removed() {
    let redactor = Redactor::new(Some(Path::new(r"C:\Users\dana.example")), None, None);
    for line in [
        r"opened C:\Users\dana.example\AppData\Local\Soyeht.next\db",
        r#"{"p":"C:\\Users\\dana.example\\AppData"}"#,
        r"share \\server\share\folder\file",
        "start /usr/local/bin/soyeht-engine now",
        "cwd=/home/dana/work/repo",
        "see ~/work/repo please",
        "file:///home/dana/work/file.txt",
        "unit at .config/systemd/user/unit.service",
    ] {
        assert_gone(
            &redactor,
            line,
            &["dana", "AppData", "usr/local", "systemd", "server", "work"],
        );
    }
}

#[test]
fn a_path_with_blanks_in_its_folders_is_removed_whole() {
    for line in [
        "opened /Users/other/My Projects/Secret Client/db.sqlite failed",
        r"opened D:\Work Stuff\Client Name\repo failed",
        "opened ~/My Projects/Secret Client/db failed",
        "opened /Users/other/Library/Application Support/Some App/db.sqlite",
        r#"{"p":"/Users/other/My Projects/Secret Client/db"}"#,
    ] {
        assert_gone(
            &redactor(),
            line,
            &[
                "Projects",
                "Secret",
                "Client",
                "Stuff",
                "Application",
                "Support",
                "Some App",
            ],
        );
    }
    // The text after the path's end stays: a quote, `: ` and a word, or a new option.
    assert_eq!(
        redactor().redact("cannot open /a/My Projects/b: permission denied"),
        "cannot open <path>: permission denied"
    );
    assert_eq!(
        redactor().redact("run /a/My Projects/b --flag"),
        "run <path> --flag"
    );
}

#[test]
fn addresses_and_machine_names_are_removed() {
    for (line, leaked) in [
        ("connect Caios-Mac-Studio.local failed", "Caios"),
        ("peer 100.64.12.7:4242 up", "100.64"),
        ("peer 192.168.1.20 up", "192.168"),
        ("peer fe80::1c2b:3d4e:5f60:7182%en0 up", "fe80"),
        ("peer 2001:db8::1 up", "2001"),
        ("peer [::1]:4242 up", "::1"),
        ("peer 2001:0db8:85a3:0000:0000:8a2e:0370:7334 up", "8a2e"),
        ("nic 02:42:ac:11:00:02 up", "02:42"),
        ("nic 9C-3D-5E-7F-10-21 up", "9C-3D"),
        ("via laptop.tail1234.ts.net ok", "tail1234"),
        ("via printer.lan ok", "printer"),
        ("the machine Danas-Studio answered", "Danas"),
    ] {
        assert_gone(&redactor(), line, &[leaked]);
    }
}

#[test]
fn the_user_name_goes_in_any_case_and_with_a_plural_or_possessive() {
    let redactor = Redactor::new(None, Some("caio"), None);
    for line in [
        "Caios-Mac-Studio ready",
        "CAIO logged in",
        "caio's folder",
        "hello Caio",
        "the caios",
    ] {
        assert_gone(&redactor, line, &["aio", "AIO"]);
    }
    // Inside a longer word it stays; so does a name under the minimum.
    assert_eq!(redactor.redact("caiofoo and acaio"), "caiofoo and acaio");
    let short = Redactor::new(None, Some("al"), None);
    assert_eq!(short.redact("alpha and al"), "alpha and al");
    let alex = Redactor::new(None, Some("alex"), None);
    assert_eq!(alex.redact("alexander and alex"), "alexander and <user>");
}

#[test]
fn links_addresses_and_secret_fields_are_removed() {
    assert_gone(
        &redactor(),
        "GET https://example.test/hook?key=abc123 from dana@example.com \
         Authorization: Bearer abcDEF123456 password=hunter2 api_key: zzz",
        &[
            "example.test",
            "abc123",
            "dana@example.com",
            "abcDEF123456",
            "hunter2",
            "zzz",
        ],
    );
}

#[test]
fn pairing_codes_pins_and_session_keys_are_removed() {
    for (line, leaked) in [
        (
            r#"{"event":"device.pair_started","pairingCode":"482913"}"#,
            "482913",
        ),
        (
            r#"{"event":"device.pair","verificationCode":"AB-12"}"#,
            "AB-12",
        ),
        ("pin=1234 given", "1234"),
        ("pin: 4455 given", "4455"),
        ("otp: 556677 sent", "556677"),
        ("x-api-key: k9z8 sent", "k9z8"),
        (r#"{"apiKey":"short1"}"#, "short1"),
        ("session=abcd1234 open", "abcd1234"),
        ("passphrase: correct horse", "correct"),
        (r#"{"privateKey":"xyz"}"#, "xyz"),
    ] {
        assert_gone(&redactor(), line, &[leaked]);
    }
}

#[test]
fn ordinary_words_that_name_a_secret_stay() {
    for line in [
        "the token was refused and the password prompt closed",
        "the pin was wrong",
        "mapping: ready, monkey: here, spinning: yes",
        "a private matter, one session ended",
    ] {
        assert_eq!(redactor().redact(line), line);
    }
}

#[test]
fn the_ids_of_panes_stay_and_a_token_beside_them_goes() {
    let uuid = "3f2a9c1e-7b4d-4e8a-9c3b-1a2b3c4d5e6f";
    let ulid = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
    let line = format!(r#"{{"event":"pane.closed","paneId":"{uuid}","workspace":"{ulid}"}}"#);
    assert_eq!(redactor().redact(&line), line);
    let clean = redactor().redact(&format!("pane {uuid} key sk-9fA2kLm4Qz7Xw1Rt8Yb3Nc5Vd6"));
    assert!(clean.contains(uuid), "{clean}");
    assert!(!clean.contains("9fA2"), "{clean}");
    // A field named like a secret loses its value even when the value is an id.
    let clean = redactor().redact(&format!(r#"{{"sessionToken":"{uuid}"}}"#));
    assert!(!clean.contains(uuid), "{clean}");
}

#[test]
fn a_long_line_with_many_secret_words_is_handled_in_one_pass() {
    let line = "token=a ".repeat(20_000);
    let clean = redactor().redact(&line);
    // The line is cut at 2,400 characters (300 of the 8-character units) before it is read.
    assert_eq!(clean, "token=<redacted> ".repeat(300));
}

#[test]
fn fields_that_only_contain_a_secret_word_survive() {
    for line in [
        r#"{"event":"pty.exit","exitCode":"137"}"#,
        r#"{"event":"x","sessionCount":"3","keyboard":"us","tokens_used":"12"}"#,
        r#"{"event":"x","statusCode":"500","monkey":"1","mapping":"on"}"#,
    ] {
        assert_eq!(redactor().redact(line), line);
    }
    for line in [
        r#"{"pairingCode":"AB12"}"#,
        r#"{"otpCode":"AB12"}"#,
        r#"{"pin":"AB12"}"#,
        r#"{"otp":"AB12"}"#,
        r#"{"session":"AB12"}"#,
        r#"{"apiKey":"AB12"}"#,
        r#"{"x-api-key":"AB12"}"#,
        r#"{"APIKey":"AB12"}"#,
    ] {
        assert_gone(&redactor(), line, &["AB12"]);
    }
}

#[test]
fn a_key_prefix_in_front_of_an_id_keeps_it_a_key_and_a_number_after_a_code_word_goes() {
    let uuid = "3f2a9c1e-7b4d-4e8a-9c3b-1a2b3c4d5e6f";
    for key in [
        format!("sk-{uuid}"),
        "sk-01ARZ3NDEKTSV4RRFFQ69G5FAV".to_owned(),
        "ghp_01ARZ3NDEKTSV4RRFFQ69G5FAV".to_owned(),
    ] {
        assert_gone(&redactor(), &format!("key {key} used"), &[&key[3..]]);
    }
    for (line, leaked) in [
        ("pairing code 482913 shown", "482913"),
        ("the pin 123456 was sent", "123456"),
        ("otp 556677 sent", "556677"),
        ("verification code 998877 sent", "998877"),
    ] {
        assert_gone(&redactor(), line, &[leaked]);
    }
    // A number that is not a code, and a word without one, stay.
    assert_eq!(redactor().redact("pin 12 and pin"), "pin 12 and pin");
    assert_eq!(redactor().redact("exit code 137"), "exit code 137");
}

#[test]
fn an_address_after_an_underscore_or_a_hyphen_goes() {
    for (line, leaked) in [
        ("peer_100.64.12.7 up", "100.64"),
        ("addr-192.168.1.9 up", "192.168"),
        ("host_fe80::1 up", "fe80"),
    ] {
        assert_gone(&redactor(), line, &[leaked]);
    }
}

#[test]
fn a_json_line_break_before_a_path_ends_the_text_before_it() {
    let clean = redactor().redact(r#"msg\n/Users/other/Secret Client/x.rs:3:4 panicked"#);
    assert!(
        !clean.contains("Secret") && !clean.contains("Client"),
        "{clean}"
    );
    assert!(clean.starts_with(r"msg\n<path>"), "{clean}");
    assert_gone(&redactor(), r#"a\t/home/o/My Stuff/b"#, &["Stuff"]);
    let win = redactor().redact(r#"msg\nC:\Users\other\My Projects\x.txt"#);
    assert!(!win.contains("Projects"), "{win}");
    assert!(win.starts_with(r"msg\n<path>"), "{win}");
    for line in [
        r"msg\r\nC:\Users\other\My Projects\x.txt",
        r"msg\r\n\\server\My Share\Projects\x.txt",
        r"msg\nmore\nC:\Users\other\My Projects\x.txt",
    ] {
        assert_gone(&redactor(), line, &["Projects", "x.txt"]);
    }
}

#[test]
fn escaped_json_and_quoted_secrets_with_blanks_are_removed() {
    for (line, leaked) in [
        (r#"{"body":"{\"password\":\"s3cr3t\"}"}"#, &["s3cr3t"][..]),
        (
            r#"{"body":"{\"passphrase\":\"correct horse battery\"}"}"#,
            &["correct", "horse", "battery"],
        ),
        (
            r#"{"body":"{\"passphrase\":\"a \\\"quoted\\\" secret\"}"}"#,
            &["quoted", "secret"],
        ),
        (
            r#"{"passphrase":"correct horse battery"}"#,
            &["correct", "horse", "battery"],
        ),
        (
            r#"{"passphrase":"a \"quoted\" secret"}"#,
            &["quoted", "secret"],
        ),
        (
            "passphrase='correct horse battery' ok",
            &["correct", "horse", "battery"],
        ),
        (
            r#"{"passphrase":"unclosed secret value"#,
            &["unclosed", "secret", "value"],
        ),
        (
            r#"{"a":"{\"b\":\"{\\\"password\\\":\\\"two words\\\",\\\"n\\\":1}\"}"}"#,
            &["two", "words"],
        ),
        (
            r#"{"password":"ends with \\","note":"kept"}"#,
            &["ends", "with"],
        ),
        (
            r#"{\"password\":\"unclosed secret"#,
            &["unclosed", "secret"],
        ),
    ] {
        assert_gone(&redactor(), line, leaked);
    }
    for (line, clean) in [
        // The text around an unclosed secret ends where it ends.
        (
            r#"{"body":"{\"password\":\"unclosed\\","event":"auth.failed"}"#,
            r#"{"body":"{\"password\":\"<redacted>\\","event":"auth.failed"}"#,
        ),
        // A quote that ends the text opens no secret.
        (
            r#"{"msg":"missing password: ","event":"auth.failed"}"#,
            r#"{"msg":"missing password: ","event":"auth.failed"}"#,
        ),
        (
            r#"{"event":"auth.failed","msg":"missing password: "}"#,
            r#"{"event":"auth.failed","msg":"missing password: "}"#,
        ),
        (
            r#"{"msg":"missing 'password': "}"#,
            r#"{"msg":"missing 'password': "}"#,
        ),
        (
            r#"{"msg":"missing \"password\": ","event":"auth.failed"}"#,
            r#"{"msg":"missing \"password\": ","event":"auth.failed"}"#,
        ),
        (
            r#"msg="missing password: " ok token="s3cr3t""#,
            r#"msg="missing password: " <redacted> token="<redacted>""#,
        ),
        (
            "it doesn't take passphrase='correct horse' ok",
            "it doesn't take passphrase='<redacted>' ok",
        ),
    ] {
        assert_eq!(redactor().redact(line), clean);
    }
    assert_eq!(
        redactor().redact("passphrase='correct horse battery' ok"),
        "passphrase='<redacted>' ok"
    );
    assert_eq!(
        redactor().redact(r#"{"body":"{\"password\":\"x\"}"}"#),
        r#"{"body":"{\"password\":\"<redacted>\"}"}"#
    );
}

#[test]
fn escapes_do_not_glue_to_secrets_addresses_or_names() {
    for (line, leaked, prefix) in [
        (r"msg\npassword=hunter2", "hunter2", r"msg\npassword="),
        (r"msg\ttoken: abc123", "abc123", r"msg\ttoken: "),
        (r"msg\\npassword=hunter2", "hunter2", r"msg\\npassword="),
        (r"msg\rpin 123456", "123456", r"msg\rpin "),
        (r"msg\npairing code 482913", "482913", r"msg\npairing code "),
        (r"msg\n100.64.12.7 up", "100.64", r"msg\n<ip>"),
        (r"msg\tfe80::1 up", "fe80", r"msg\t<ip>"),
        (r"msg\r02:42:ac:11:00:02 up", "02:42", r"msg\r<mac>"),
        (r"msg\nstudio.local up", "studio", r"msg\n<host>"),
        (
            r"msg\ndana.example logged in",
            "dana.example",
            r"msg\n<user>",
        ),
        (
            r"msg\tDanas-Studio answered",
            "Danas-Studio",
            r"msg\t<host>",
        ),
        (
            r"msg\rdana@example.com",
            "dana@example.com",
            r"msg\r<email>",
        ),
        (
            r"msg\nmySecretTokenValue1234567890",
            "mySecretToken",
            r"msg\n<redacted>",
        ),
    ] {
        let clean = assert_gone(&redactor(), line, &[leaked]);
        assert!(clean.starts_with(prefix), "{line} -> {clean}");
    }
    // After two backslashes the letter may be the first of the name.
    for (line, leaked) in [
        (r"prefix\\token=hunter2", "hunter2"),
        (r"\token=hunter2", "hunter2"),
        (r"foo\\nas.local", "nas.local"),
        (r"x\\tA1b2C3d4E5f6G7h8I9j0K1l", "A1b2"),
        (r#"{"p":"\\\\server\\share\\file"}"#, "server"),
        (r#"{"p":"\\\\server\\share\\file"}"#, "share"),
    ] {
        assert_gone(&redactor(), line, &[leaked]);
    }
    let uuid = r"msg\n3f2a9c1e-7b4d-4e8a-9c3b-1a2b3c4d5e6f";
    assert_eq!(redactor().redact(uuid), uuid);
    let plain = r#"{"event":"x","msg":"first\nsecond\nthird"}"#;
    assert_eq!(redactor().redact(plain), plain);
}

#[test]
fn file_urls_with_blanks_and_windows_paths_with_ntr_folders_are_removed() {
    for (line, leaked) in [
        (
            "open file:///Users/other/My Projects/Secret Client/db.sqlite failed",
            &["Projects", "Secret", "Client"][..],
        ),
        (
            "open file:///home/other/Work Files/doc.txt: permission denied",
            &["Work", "Files"],
        ),
        (
            "open file:///C:/Users/other/My Docs/file.txt --flag",
            &["Docs", "file.txt"],
        ),
        (
            r#"{"u":"file:///Users/other/My Projects/a.txt"}"#,
            &["Projects", "a.txt"],
        ),
        (r"open work\notes\x.txt", &["work", "notes", "x.txt"]),
        (r"open work\temp\x.txt", &["work", "temp", "x.txt"]),
        (r"open work\readme\x.txt", &["work", "readme", "x.txt"]),
        (r"open work\\notes\\x.txt", &["work", "notes", "x.txt"]),
        (r"open work\\temp\\readme.txt", &["work", "temp", "readme"]),
        (r"open a\b\notes", &["notes"]),
    ] {
        assert_gone(&redactor(), line, leaked);
    }
    assert_eq!(
        redactor().redact("open file:///home/other/Work Files/doc.txt: permission denied"),
        "open <url>: permission denied"
    );
    assert_eq!(
        redactor().redact("open file:///C:/Users/other/My Docs/file.txt --flag"),
        "open <url> --flag"
    );
}

#[test]
fn a_backslash_before_a_closing_quote_hides_no_later_secret() {
    for (line, leaked) in [
        (
            r#"{"a":"\\","password":"!my secret"}"#,
            &["my", "secret"][..],
        ),
        (
            r#"{"body":"{\"a\":\"\\\\\",\"password\":\"!secret\"}"}"#,
            &["secret"],
        ),
        (
            r#"{"body":"msg\\nC:\\\\Users\\\\other\\\\My Projects\\\\x.txt"}"#,
            &["other", "Projects", "x.txt"],
        ),
        (
            r#"{"body":"msg\\nfile:///Users/other/My Projects/x.txt"}"#,
            &["other", "Projects", "x.txt"],
        ),
    ] {
        assert_gone(&redactor(), line, leaked);
    }
    let line = r#"{"body":"{\"msg\":\"missing password: \",\"event\":\"auth.failed\"}"}"#;
    let clean = redactor().redact(line);
    assert!(clean.contains(r#"password: \"#), "{clean}");
}

#[test]
fn a_huge_line_takes_a_bounded_time() {
    let started = std::time::Instant::now();
    for unit in ["a=", "a:", "/a ", "a/b/", "token=", "1.2.3.", "a@"] {
        let line = unit.repeat(200_000 / unit.len());
        let clean = redactor().redact(&line);
        assert!(
            clean.chars().count() <= 20_000,
            "{unit}: the line was cut first"
        );
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
}
