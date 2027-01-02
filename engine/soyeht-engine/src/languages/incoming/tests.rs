use super::*;
use crate::languages::{
    Service,
    state::{OpenDocument, Query},
};
use soyeht_lsp::encode;
use soyeht_protocol::{DiagnosticSeverity, EditorLanguage};

const URI: &str = "file:///workspace/main.rs";
const SYMBOLS: &str = "symbols:file-1:1";

/// A server that has one file open and waits for its symbols, which are request 1.
fn waiting_server() -> Server {
    let mut server = Server::new("workspace", "/workspace", EditorLanguage::Rust).unwrap();
    server.state = LspState::Ready;
    let document = OpenDocument {
        file_id: "file-1".into(),
        revision: 1,
        generation: 1,
    };
    server.documents.insert(URI.into(), document);
    let query = Query {
        kind: RequestKind::Symbols,
        file_id: "file-1".into(),
        revision: 1,
        uri: URI.into(),
        position: None,
        mutation: None,
    };
    let request = server.queue(SYMBOLS, query).unwrap().unwrap();
    assert_eq!(request["id"], 1);
    server
}

fn frame(body: &str) -> Vec<u8> {
    format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}

fn publishing(diagnostics: &[Value]) -> Vec<u8> {
    let params = json!({"uri":URI,"diagnostics":diagnostics});
    let method = "textDocument/publishDiagnostics";
    encode(&json!({"jsonrpc":"2.0","method":method,"params":params})).unwrap()
}

fn diagnostic(severity: u32, message: &str) -> Value {
    let place = json!({"line":0,"character":0});
    json!({"range":{"start":place,"end":place},"severity":severity,"message":message})
}

#[test]
fn diagnostic_publication_is_bounded_after_wire_expansion() {
    let item = FileDiagnostic {
        diagnostic_id: "d".repeat(36),
        range: TextRange {
            start: TextPosition { line: 0, column: 0 },
            end: TextPosition { line: 0, column: 1 },
        },
        severity: DiagnosticSeverity::Warning,
        message: "x".repeat(soyeht_protocol::limits::DIAGNOSTIC_MESSAGE_CHARS),
        source: "server".into(),
    };
    let (items, omitted) = bounded_diagnostics("file-1", 7, vec![item; 500]).unwrap();
    let event = json!({"fileId":"file-1","revision":"7","items":items});
    assert!(
        serde_json::to_vec(&event).unwrap().len() <= soyeht_protocol::limits::JSON_BYTES - 1024
    );
    assert!(omitted > 0);
}

#[test]
fn a_message_that_cannot_be_used_costs_only_itself() {
    let mut server = waiting_server();
    let too_long = "x".repeat(limits::JSON_BYTES);
    let answer = json!({"jsonrpc":"2.0","id":1,"result":[]});
    let bytes = [
        frame("{no json"),
        frame(&format!(
            r#"{{"jsonrpc":"2.0","method":"log","params":"{too_long}"}}"#
        )),
        encode(&json!({"jsonrpc":"2.0","id":9,"result":null})).unwrap(),
        publishing(&[diagnostic(1, "kept")]),
        encode(&answer).unwrap(),
    ]
    .concat();

    let updates = server.accept(&bytes).unwrap();

    assert_eq!(updates[0].items[0].message, "kept");
    assert_eq!(server.completed(SYMBOLS).unwrap().result, json!([]));
    assert_eq!(server.skipped.attempts(), 3);
}

#[test]
fn an_answer_that_cannot_be_read_fails_its_request_and_no_other() {
    let too_long = "x".repeat(limits::JSON_BYTES);
    for body in [
        format!(r#"{{"jsonrpc":"2.0","result":"{too_long}","id":1}}"#),
        r#"{"jsonrpc":"2.0","id":1,"result":}"#.into(),
    ] {
        let mut server = waiting_server();
        assert!(server.accept(&frame(&body)).unwrap().is_empty());
        let completed = server.completed(SYMBOLS).unwrap();
        assert!(
            completed
                .error
                .as_ref()
                .unwrap()
                .contains("could not be read")
        );
        assert_eq!(server.state, LspState::Ready);
    }
}

#[test]
fn a_server_that_refuses_to_start_does_not_stay_starting() {
    for answer in [
        json!({"jsonrpc":"2.0","id":1,"error":{"code":-32603,"message":"no toolchain"}}),
        json!({"jsonrpc":"2.0","id":1}),
    ] {
        let mut server = Server::new("workspace", "/workspace", EditorLanguage::Rust).unwrap();
        server.client.initialize("file:///workspace", None).unwrap();
        let refused = server.accept(&encode(&answer).unwrap());
        assert!(
            matches!(
                &refused,
                Err(errors::Error::Lsp(soyeht_lsp::Error::Refused(_)))
            ),
            "{refused:?}"
        );
    }
}

#[test]
fn what_is_left_out_of_the_diagnostics_of_a_file_is_noted_until_nothing_is() {
    let mut server = waiting_server();
    let mut many = vec![diagnostic(4, "hint"); 500];
    many.push(diagnostic(1, "error"));
    many.push(json!({"message":"nowhere"}));

    let updates = server.accept(&publishing(&many)).unwrap();
    assert_eq!(updates[0].items[0].severity, DiagnosticSeverity::Error);
    assert_eq!(server.diagnostics["file-1"].len(), 500);
    assert_eq!(server.lost_diagnostics["file-1"], (1, 1));

    server.accept(&publishing(&[])).unwrap();
    assert!(server.diagnostics["file-1"].is_empty());
    assert!(server.lost_diagnostics.is_empty());

    // They go with the diagnostics of the text before.
    server.accept(&publishing(&many)).unwrap();
    server.retain_current_revision("file-1", 1);
    assert_eq!(server.lost_diagnostics.len(), 1);
    server.retain_current_revision("file-1", 2);
    assert!(server.diagnostics.is_empty() && server.lost_diagnostics.is_empty());
}

#[test]
fn the_messages_a_new_process_loses_are_counted_from_the_start() {
    let mut server = waiting_server();
    server.accept(&[frame("{"), frame("{")].concat()).unwrap();
    assert_eq!(server.skipped.attempts(), 2);
    server.restart("lost").unwrap();
    assert_eq!(server.skipped.attempts(), 0);
}

#[test]
fn diagnostics_match_equivalent_uris_and_drop_older_versions() {
    let mut server = waiting_server();
    server.documents.insert(
        "file:///C:/work/caf%C3%A9.rs".into(),
        OpenDocument {
            file_id: "win".into(),
            revision: 3,
            generation: 1,
        },
    );
    let publish = |uri: &str, version: Option<i64>, message: &str| {
        let mut params = json!({"uri": uri, "diagnostics": [diagnostic(1, message)]});
        if let Some(version) = version {
            params["version"] = json!(version);
        }
        encode(&json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":params}))
            .unwrap()
    };
    // Older version is dropped even when the URI matches.
    let stale = server
        .accept(&publish("file:///c%3a/work/caf%c3%a9.rs", Some(2), "old"))
        .unwrap();
    assert!(stale.is_empty());
    assert!(!server.diagnostics.contains_key("win"));

    // Current version with differing drive/colon/hex case is accepted.
    let current = server
        .accept(&publish("file:///c%3a/work/caf%c3%a9.rs", Some(3), "now"))
        .unwrap();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].file_id, "win");
    assert_eq!(current[0].items[0].message, "now");

    // Unversioned publication is taken as now.
    let unversioned = server
        .accept(&publish("file:///c%3A/work/caf%c3%a9.rs", None, "latest"))
        .unwrap();
    assert_eq!(unversioned[0].items[0].message, "latest");
}

#[test]
fn a_long_message_that_has_come_in_part_does_not_stop_the_server_from_being_stored() {
    let stored = |server: Server| {
        let mut service = Service::default();
        let key = service.insert(server).unwrap();
        let checkpoint = service.checkpoint(&key).unwrap();
        assert!(serde_json::to_vec(&checkpoint.payload).unwrap().len() <= limits::JSON_BYTES);
        Service::restore(vec![checkpoint])
            .unwrap()
            .get(&key)
            .unwrap()
            .clone()
    };
    let mut server = waiting_server();
    let answer = frame(&format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":"{}"}}"#,
        "x".repeat(limits::JSON_BYTES - 100)
    ));
    let (begin, end) = answer.split_at(answer.len() - 10);
    server.accept(begin).unwrap();

    // An engine that starts again has not the part that came: it starts the server again.
    let mut restored = stored(server.clone());
    assert!(restored.cut);
    assert!(restored.query(SYMBOLS).is_some());
    restored.restart("cut").unwrap();
    assert!(!stored(restored).cut);

    // This engine reads the rest.
    server.accept(end).unwrap();
    assert!(server.completed(SYMBOLS).unwrap().error.is_none());
    assert!(!server.cut);
}

#[test]
fn diagnostics_are_ignored_until_ready_and_opened_in_current_generation() {
    let mut server = Server::new("workspace", "/workspace", EditorLanguage::Rust).unwrap();
    server.documents.insert(
        URI.into(),
        OpenDocument {
            file_id: "file-1".into(),
            revision: 1,
            generation: 0,
        },
    );

    // Unopened placeholder while Starting is ignored.
    assert!(
        server
            .accept(&publishing(&[diagnostic(1, "early")]))
            .unwrap()
            .is_empty()
    );
    assert!(server.diagnostics.is_empty());

    // Ready but not yet opened in this generation (generation 0 != 1) is still ignored.
    server.state = LspState::Ready;
    assert!(
        server
            .accept(&publishing(&[diagnostic(1, "unopened")]))
            .unwrap()
            .is_empty()
    );
    assert!(server.diagnostics.is_empty());

    // Once opened in the current generation, diagnostics are accepted.
    server.documents.get_mut(URI).unwrap().generation = server.generation;
    let updates = server
        .accept(&publishing(&[diagnostic(1, "current")]))
        .unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(server.diagnostics["file-1"][0].message, "current");
}
