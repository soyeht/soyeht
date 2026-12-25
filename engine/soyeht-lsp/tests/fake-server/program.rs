#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};
use soyeht_lsp::{Decoder, Message, encode};
use std::io::{self, Read, Write};

/// Where the fake server writes what it was started with, in its working directory (the project
/// folder), so a test reads the arguments, the environment and the `initializationOptions` the
/// engine gave it for the trust of the folder.
const RECORD: &str = ".soyeht-fake-lsp-record.json";

/// Where a client says that it reads the symbols of a document as a tree.
const READS_A_TREE: &str =
    "/params/capabilities/textDocument/documentSymbol/hierarchicalDocumentSymbolSupport";

fn record(initialized: bool, options: Option<&Value>) -> io::Result<()> {
    let argv: Vec<String> = std::env::args().collect();
    let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    let record =
        json!({"argv":argv,"env":env,"initialized":initialized,"initializationOptions":options});
    std::fs::write(
        RECORD,
        serde_json::to_vec(&record).map_err(io::Error::other)?,
    )
}

fn main() -> io::Result<()> {
    record(false, None)?;
    let mut decoder = Decoder::default();
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut bytes = [0_u8; 4096];
    let mut tree = false;
    loop {
        let count = input.read(&mut bytes)?;
        if count == 0 {
            return Ok(());
        }
        let messages = decoder.push(&bytes[..count]).map_err(io::Error::other)?;
        for message in messages {
            let Message::Value(message) = message else {
                continue;
            };
            for frame in noise(&message) {
                output.write_all(&frame)?;
            }
            if message.get("method").and_then(Value::as_str) == Some("initialize") {
                record(true, message.pointer("/params/initializationOptions"))?;
                tree = message.pointer(READS_A_TREE) == Some(&Value::Bool(true));
            }
            for response in respond(&message, tree) {
                output.write_all(&encode(&response).map_err(io::Error::other)?)?;
                output.flush()?;
            }
        }
    }
}

fn respond(message: &Value, tree: bool) -> Vec<Value> {
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return Vec::new();
    };
    let id = message.get("id").cloned();
    match (method, id) {
        ("initialize", Some(id)) => vec![reply(
            id,
            json!({"capabilities":{
            "positionEncoding":"utf-16","textDocumentSync":1,"documentSymbolProvider":true,
            "definitionProvider":true,"referencesProvider":true,"documentFormattingProvider":true}}),
        )],
        ("textDocument/documentSymbol", Some(id)) => vec![reply(id, symbols(&uri(message), tree))],
        ("textDocument/definition", Some(id)) => vec![reply(
            id,
            json!({
            "uri":uri(message),"range":range(0,3,0,7)}),
        )],
        ("textDocument/references", Some(id)) => vec![reply(
            id,
            json!([{
            "uri":uri(message),"range":range(1,4,1,8)}, {
            "uri":"file:///outside/private.rs","range":range(0,0,0,1)}]),
        )],
        ("textDocument/formatting", Some(id)) => vec![reply(
            id,
            json!([{
            "range":range(0,0,0,0),"newText":"// formatted\n"}]),
        )],
        ("shutdown", Some(id)) => vec![reply(id, Value::Null)],
        ("textDocument/didOpen" | "textDocument/didChange", None) => vec![json!({
            "jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{
                "uri":uri(message),"diagnostics":[{
                    "range":range(1,4,1,8),"severity":2,
                    "message":"deterministic warning","source":"soyeht-fake-lsp"}]}})],
        _ => Vec::new(),
    }
}

/// What a server at fault says about `noisy.rs`: before its diagnostics a message longer than a client
/// holds, one that is no JSON and the answer to a request nobody made; and for its symbols an answer
/// too long to hold.
fn noise(message: &Value) -> Vec<Vec<u8>> {
    let about = uri(message);
    if !about.as_str().is_some_and(|uri| uri.ends_with("/noisy.rs")) {
        return Vec::new();
    }
    let long = "x".repeat(soyeht_lsp::DOCUMENT_BYTES);
    let bodies = match message["method"].as_str() {
        Some("textDocument/didOpen") => vec![
            format!(r#"{{"jsonrpc":"2.0","method":"window/logMessage","params":"{long}"}}"#),
            "{no json".into(),
            r#"{"jsonrpc":"2.0","id":900,"result":[]}"#.into(),
        ],
        Some("textDocument/documentSymbol") => {
            let id = &message["id"];
            vec![format!(
                r#"{{"jsonrpc":"2.0","result":"{long}","id":{id}}}"#
            )]
        }
        _ => Vec::new(),
    };
    let frame = |body: String| format!("Content-Length: {}\r\n\r\n{body}", body.len());
    bodies.into_iter().map(|body| frame(body).into()).collect()
}

/// The symbols of `main.rs`, or for `kinds.rs` one symbol of every kind the protocol defines and one
/// of a kind it does not, inside a module. As real servers do, it gives the tree only to a client
/// that reads it, and a flat list to any other; for `flat.rs` it gives the flat list always.
fn symbols(uri: &Value, tree: bool) -> Value {
    let name = uri.as_str().and_then(|uri| uri.rsplit('/').next());
    if !matches!(name, Some("kinds.rs" | "flat.rs")) {
        return json!([{
            "name":"main","kind":12,"range":range(0,0,2,1),"selectionRange":range(0,3,0,7)}]);
    }
    let kinds = (1..=26).chain([99]);
    if tree && name == Some("kinds.rs") {
        let children: Vec<_> = kinds
            .map(|kind| {
                json!({"name":format!("kind-{kind}"),"kind":kind,
                    "range":range(kind,0,kind,9),"selectionRange":range(kind,3,kind,7)})
            })
            .collect();
        return json!([{"name":"all","kind":2,"range":range(0,0,99,9),
            "selectionRange":range(0,3,0,7),"children":children}]);
    }
    kinds
        .map(|kind| {
            json!({"name":format!("kind-{kind}"),"kind":kind,"containerName":"all",
                "location":{"uri":uri,"range":range(kind,3,kind,9)}})
        })
        .collect()
}

fn reply(id: Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":result})
}

fn range(sl: u32, sc: u32, el: u32, ec: u32) -> Value {
    json!({"start":{"line":sl,"character":sc},"end":{"line":el,"character":ec}})
}

fn uri(message: &Value) -> Value {
    message
        .pointer("/params/textDocument/uri")
        .cloned()
        .unwrap_or_else(|| json!("file:///workspace/main.rs"))
}
