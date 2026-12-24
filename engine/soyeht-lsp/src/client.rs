use crate::model::{diagnostic, edit, location, symbol};
use crate::{Diagnostic, Error, Location, Result, Symbol, TextEdit};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const PENDING_LIMIT: usize = 128;
const RESULT_LIMIT: usize = 500;
const DID_CHANGE: &str = "textDocument/didChange";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequestKind {
    Initialize,
    Symbols,
    Definition,
    References,
    Formatting,
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub kind: RequestKind,
    pub context: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Response {
        call: Call,
        result: Value,
    },
    Failure {
        call: Call,
        code: i64,
        message: String,
    },
    Diagnostics(Publication),
    Notification {
        method: String,
        params: Value,
    },
}

/// What a server says is wrong in one document.
#[derive(Debug, Clone, PartialEq)]
pub struct Publication {
    pub uri: String,
    pub diagnostics: Vec<Diagnostic>,
    /// How many more the server sent, after these, that were too many to keep.
    pub omitted: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Client {
    next_id: u64,
    pending: BTreeMap<u64, Call>,
}

impl Client {
    pub fn request(&mut self, kind: RequestKind, params: Value, context: &str) -> Result<Value> {
        if self.pending.len() >= PENDING_LIMIT {
            return Err(Error::RequestLimit);
        }
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(Error::RequestIdExhausted)?;
        self.pending.insert(
            self.next_id,
            Call {
                kind,
                context: context.to_owned(),
            },
        );
        Ok(json!({"jsonrpc":"2.0","id":self.next_id,"method":method(kind),"params":params}))
    }

    /// The `initialize` request. `options` are the server's `initializationOptions`, which carry
    /// the settings that keep it from running a folder's code while the folder is restricted.
    pub fn initialize(&mut self, root_uri: &str, options: Option<&Value>) -> Result<Value> {
        let mut params = json!({
            "processId":null,
            "rootUri":root_uri,
            "capabilities":{
                "general":{"positionEncodings":["utf-16"]},
                "textDocument":{
                    "publishDiagnostics":{},"documentSymbol":{},"definition":{},
                    "references":{},"formatting":{}
                }
            },
            "clientInfo":{"name":"Soyeht","version":env!("CARGO_PKG_VERSION")}
        });
        if let Some(options) = options {
            params["initializationOptions"] = options.clone();
        }
        self.request(RequestKind::Initialize, params, "initialize")
    }

    pub fn symbols(&mut self, uri: &str, context: &str) -> Result<Value> {
        self.request(RequestKind::Symbols, document(uri), context)
    }

    pub fn definition(
        &mut self,
        uri: &str,
        position: PositionValue,
        context: &str,
    ) -> Result<Value> {
        self.request(RequestKind::Definition, position.params(uri), context)
    }

    pub fn references(
        &mut self,
        uri: &str,
        position: PositionValue,
        context: &str,
    ) -> Result<Value> {
        let mut params = position.params(uri);
        params["context"] = json!({"includeDeclaration":true});
        self.request(RequestKind::References, params, context)
    }

    pub fn formatting(&mut self, uri: &str, context: &str) -> Result<Value> {
        self.request(
            RequestKind::Formatting,
            json!({"textDocument":{"uri":uri},"options":{"tabSize":4,"insertSpaces":true}}),
            context,
        )
    }

    pub fn accept(&mut self, value: Value) -> Result<Incoming> {
        if value.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Err(Error::InvalidMessage);
        }
        if let Some(method) = value.get("method").and_then(Value::as_str) {
            let params = value.get("params").cloned().unwrap_or_else(|| json!({}));
            if method == "textDocument/publishDiagnostics" {
                return diagnostics(params);
            }
            return Ok(Incoming::Notification {
                method: method.to_owned(),
                params,
            });
        }
        let id = value
            .get("id")
            .and_then(Value::as_u64)
            .ok_or(Error::InvalidResponseId)?;
        let call = self.pending.remove(&id).ok_or(Error::UnmatchedResponse)?;
        if let Some(error) = value.get("error") {
            return Ok(Incoming::Failure {
                call,
                code: error
                    .get("code")
                    .and_then(Value::as_i64)
                    .ok_or(Error::InvalidMessage)?,
                message: error
                    .get("message")
                    .and_then(Value::as_str)
                    .filter(|message| message.len() <= 4096)
                    .ok_or(Error::InvalidMessage)?
                    .to_owned(),
            });
        }
        let result = value.get("result").cloned().ok_or(Error::InvalidMessage)?;
        Ok(Incoming::Response { call, result })
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    pub fn has_context(&self, context: &str) -> bool {
        self.pending.values().any(|call| call.context == context)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionValue {
    pub line: u32,
    pub character: u32,
}

impl PositionValue {
    fn params(self, uri: &str) -> Value {
        json!({"textDocument":{"uri":uri},"position":{"line":self.line,"character":self.character}})
    }
}

pub fn initialized() -> Value {
    json!({"jsonrpc":"2.0","method":"initialized","params":{}})
}

pub fn did_open(uri: &str, language_id: &str, version: i64, text: &str) -> Value {
    json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{
        "uri":uri,"languageId":language_id,"version":version,"text":text}}})
}

pub fn did_change(uri: &str, version: i64, text: &str) -> Value {
    json!({"jsonrpc":"2.0","method":DID_CHANGE,"params":{"textDocument":{
        "uri":uri,"version":version},"contentChanges":[{"text":text}]}})
}

/// The document `message` changes, when it is one [`did_change`] made.
pub fn changed_document(message: &Value) -> Option<&str> {
    message["params"]["textDocument"]["uri"]
        .as_str()
        .filter(|_| message["method"] == DID_CHANGE)
}

pub fn symbols(value: &Value) -> Result<Vec<Symbol>> {
    array_or_null(value)?.iter().map(symbol).collect()
}

pub fn locations(value: &Value) -> Result<Vec<Location>> {
    if value.is_object() {
        return Ok(vec![location(value)?]);
    }
    array_or_null(value)?.iter().map(location).collect()
}

pub fn edits(value: &Value) -> Result<Vec<TextEdit>> {
    array_or_null(value)?.iter().map(edit).collect()
}

fn diagnostics(params: Value) -> Result<Incoming> {
    let uri = params
        .get("uri")
        .and_then(Value::as_str)
        .filter(|value| value.len() <= 4096)
        .ok_or(Error::InvalidPayload("diagnostic uri"))?
        .to_owned();
    let values = params
        .get("diagnostics")
        .and_then(Value::as_array)
        .ok_or(Error::InvalidPayload("diagnostics"))?;
    let kept = values.iter().take(RESULT_LIMIT);
    Ok(Incoming::Diagnostics(Publication {
        uri,
        diagnostics: kept.map(diagnostic).collect::<Result<_>>()?,
        omitted: values.len().saturating_sub(RESULT_LIMIT),
    }))
}

fn array_or_null(value: &Value) -> Result<&[Value]> {
    if value.is_null() {
        return Ok(&[]);
    }
    let values = value
        .as_array()
        .map(Vec::as_slice)
        .ok_or(Error::InvalidPayload("result"))?;
    if values.len() > RESULT_LIMIT {
        return Err(Error::InvalidPayload("result"));
    }
    Ok(values)
}

fn document(uri: &str) -> Value {
    json!({"textDocument":{"uri":uri}})
}

fn method(kind: RequestKind) -> &'static str {
    match kind {
        RequestKind::Initialize => "initialize",
        RequestKind::Symbols => "textDocument/documentSymbol",
        RequestKind::Definition => "textDocument/definition",
        RequestKind::References => "textDocument/references",
        RequestKind::Formatting => "textDocument/formatting",
        RequestKind::Shutdown => "shutdown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soyeht_protocol::limits;

    #[test]
    fn restart_state_preserves_request_correlation_and_utf16_capability() {
        let mut client = Client::default();
        let initialize = client.initialize("file:///workspace", None).unwrap();
        assert_eq!(
            initialize["params"]["capabilities"]["general"]["positionEncodings"][0],
            "utf-16"
        );
        let bytes = serde_json::to_vec(&client).unwrap();
        let mut restored: Client = serde_json::from_slice(&bytes).unwrap();
        let incoming = restored
            .accept(json!({"jsonrpc":"2.0","id":1,"result":{"capabilities":{}}}))
            .unwrap();
        assert!(matches!(
            incoming,
            Incoming::Response {
                call: Call {
                    kind: RequestKind::Initialize,
                    ..
                },
                ..
            }
        ));
        assert_eq!(restored.pending(), 0);
    }

    #[test]
    fn mappings_cover_diagnostics_symbols_locations_and_edits() {
        let range = json!({"start":{"line":1,"character":2},"end":{"line":1,"character":5}});
        let mut client = Client::default();
        let event = client.accept(json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{
            "uri":"file:///workspace/main.rs","diagnostics":[{"range":range,"severity":2,"message":"warning","source":"fake"}]}})).unwrap();
        assert!(
            matches!(event, Incoming::Diagnostics(published) if published.diagnostics[0].severity == soyeht_protocol::DiagnosticSeverity::Warning)
        );
        assert_eq!(
            symbols(&json!([{"name":"main","kind":12,"range":range,"selectionRange":range}]))
                .unwrap()[0]
                .name,
            "main"
        );
        assert_eq!(
            locations(&json!({"uri":"file:///workspace/main.rs","range":range}))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            edits(&json!([{"range":range,"newText":"formatted"}])).unwrap()[0].text,
            "formatted"
        );
    }

    fn published(diagnostics: Value) -> Publication {
        let incoming = Client::default()
            .accept(json!({
                "jsonrpc":"2.0","method":"textDocument/publishDiagnostics",
                "params":{"uri":"file:///workspace/main.rs","diagnostics":diagnostics}
            }))
            .unwrap();
        let Incoming::Diagnostics(publication) = incoming else {
            panic!("not a publication: {incoming:?}");
        };
        publication
    }

    fn saying(message: &str) -> Value {
        let place = json!({"line":1,"character":2});
        json!({"range":{"start":place,"end":place},"severity":1,"message":message,"source":"fake"})
    }

    #[test]
    fn a_message_over_the_limit_is_cut_and_the_others_are_kept() {
        let limit = limits::DIAGNOSTIC_MESSAGE_CHARS;
        let exact = "界".repeat(limit);
        let publication = published(json!([
            saying("first"),
            saying(&"é".repeat(limit + 1)),
            // Under the limit in characters and three times over it in bytes.
            saying(&exact),
            saying("last"),
        ]));
        let messages: Vec<_> = publication
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .collect();
        let cut = format!("{}…", "é".repeat(limit - 1));
        assert_eq!(messages, ["first", &cut, &exact, "last"]);
        assert_eq!(cut.chars().count(), limit);
        assert_eq!(publication.omitted, 0);
    }

    #[test]
    fn a_long_source_is_cut_and_the_diagnostic_is_kept() {
        let mut value = saying("message");
        value["source"] = json!("é".repeat(129));
        let publication = published(json!([value]));
        assert_eq!(
            publication.diagnostics[0].source,
            format!("{}…", "é".repeat(127))
        );
    }

    #[test]
    fn too_many_diagnostics_lose_the_last_ones_and_say_how_many() {
        let all: Vec<_> = (0..RESULT_LIMIT + 3)
            .map(|index| saying(&index.to_string()))
            .collect();
        let publication = published(json!(all));
        assert_eq!(publication.diagnostics.len(), RESULT_LIMIT);
        let last = (RESULT_LIMIT - 1).to_string();
        assert_eq!(publication.diagnostics[RESULT_LIMIT - 1].message, last);
        assert_eq!(publication.omitted, 3);
    }

    #[test]
    fn result_collections_and_pending_contexts_are_bounded() {
        let mut client = Client::default();
        client
            .symbols("file:///workspace/main.rs", "symbols:file-1:1")
            .unwrap();
        assert!(client.has_context("symbols:file-1:1"));
        assert!(!client.has_context("symbols:file-2:1"));
        assert!(matches!(
            symbols(&json!(vec![Value::Null; RESULT_LIMIT + 1])),
            Err(Error::InvalidPayload("result"))
        ));
    }

    #[test]
    fn remote_failure_keeps_request_identity_for_the_caller() {
        let mut client = Client::default();
        let request = client
            .symbols("file:///workspace/main.rs", "symbols:file-1:1")
            .unwrap();
        let incoming = client
            .accept(json!({
                "jsonrpc":"2.0","id":request["id"],
                "error":{"code":-32001,"message":"index unavailable"}
            }))
            .unwrap();
        assert!(matches!(
            incoming,
            Incoming::Failure { call, code: -32001, message }
                if call.context == "symbols:file-1:1" && message == "index unavailable"
        ));
    }
}
