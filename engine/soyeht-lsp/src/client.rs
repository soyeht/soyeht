use crate::diagnostics::publication;
use crate::model::{cut, edit, location};
use crate::symbols::LAST_KIND;
use crate::{Error, Location, Message, Publication, Result, TextEdit};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const PENDING_LIMIT: usize = 128;
pub(crate) const RESULT_LIMIT: usize = 500;
/// The longest text of an error of a server that is told, in characters.
const ERROR_CHARS: usize = 1024;
/// What JSON-RPC calls an answer that is no JSON.
const PARSE_ERROR: i64 = -32700;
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
    /// A message that says nothing to us, and why: it cannot be read, or nobody asked for it.
    Skipped(&'static str),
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
                    "publishDiagnostics":{},"documentSymbol":{
                        "hierarchicalDocumentSymbolSupport":true,
                        "symbolKind":{"valueSet":(1..=LAST_KIND).collect::<Vec<_>>()}
                    },"definition":{},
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

    /// Reads one message of the server. One that cannot be read, or that answers nothing that was
    /// asked, costs nothing else: only the request it answers, if there is one.
    pub fn read(&mut self, message: Message) -> Incoming {
        let value = match message {
            Message::Value(value) => value,
            Message::Unreadable { answers, kind } => return self.unreadable(answers, kind),
        };
        let id = value.get("id").and_then(Value::as_u64);
        let method = value.get("method").and_then(Value::as_str);
        if value.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return self.unreadable(id.filter(|_| method.is_none()), "not_json_rpc");
        }
        if let Some(method) = method {
            let params = value.get("params").cloned().unwrap_or_else(|| json!({}));
            if method == "textDocument/publishDiagnostics" {
                return publication(&params)
                    .map_or(Incoming::Skipped("diagnostics"), Incoming::Diagnostics);
            }
            return Incoming::Notification {
                method: method.to_owned(),
                params,
            };
        }
        if let Some(error) = value.get("error").filter(|error| !error.is_null()) {
            let message = error.get("message").and_then(Value::as_str);
            return self.failure(
                id,
                error.get("code").and_then(Value::as_i64).unwrap_or(0),
                &cut(message.unwrap_or("no message"), ERROR_CHARS),
                "unmatched_answer",
            );
        }
        let Some(result) = value.get("result").cloned() else {
            return self.unreadable(id, "no_result");
        };
        match id.and_then(|id| self.pending.remove(&id)) {
            Some(call) => Incoming::Response { call, result },
            None => Incoming::Skipped("unmatched_answer"),
        }
    }

    fn unreadable(&mut self, answers: Option<u64>, kind: &'static str) -> Incoming {
        let message = format!("its answer could not be read ({kind})");
        self.failure(answers, PARSE_ERROR, &message, kind)
    }

    /// The failure of the request `id`, or nothing but `kind` when nobody asked it.
    fn failure(
        &mut self,
        id: Option<u64>,
        code: i64,
        message: &str,
        kind: &'static str,
    ) -> Incoming {
        match id.and_then(|id| self.pending.remove(&id)) {
            Some(call) => Incoming::Failure {
                call,
                code,
                message: message.to_owned(),
            },
            None => Incoming::Skipped(kind),
        }
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    pub fn has_context(&self, context: &str) -> bool {
        self.pending.values().any(|call| call.context == context)
    }

    /// Gives up on every pending request with `context`, freeing its slot. A late answer is
    /// skipped as unmatched.
    pub fn forget_context(&mut self, context: &str) -> bool {
        let before = self.pending.len();
        self.pending.retain(|_, call| call.context != context);
        self.pending.len() != before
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

pub fn did_close(uri: &str) -> Value {
    json!({"jsonrpc":"2.0","method":"textDocument/didClose","params":{"textDocument":{"uri":uri}}})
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

/// The places an answer names: the first [`RESULT_LIMIT`].
pub fn locations(value: &Value) -> Result<Vec<Location>> {
    if value.is_object() {
        return Ok(vec![location(value)?]);
    }
    let values = array_or_null(value)?.iter().take(RESULT_LIMIT);
    values.map(location).collect()
}

/// The edits of an answer. A part of them would leave the text half changed, so too many are refused.
pub fn edits(value: &Value) -> Result<Vec<TextEdit>> {
    let values = array_or_null(value)?;
    if values.len() > RESULT_LIMIT {
        return Err(Error::InvalidPayload("edits"));
    }
    values.iter().map(edit).collect()
}

fn array_or_null(value: &Value) -> Result<&[Value]> {
    if value.is_null() {
        return Ok(&[]);
    }
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or(Error::InvalidPayload("result"))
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
        let incoming = restored.read(Message::Value(
            json!({"jsonrpc":"2.0","id":1,"result":{"capabilities":{}}}),
        ));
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
    fn mappings_cover_diagnostics_locations_and_edits() {
        let range = json!({"start":{"line":1,"character":2},"end":{"line":1,"character":5}});
        let mut client = Client::default();
        let event = client.read(Message::Value(json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{
            "uri":"file:///workspace/main.rs","diagnostics":[{"range":range,"severity":2,"message":"warning","source":"fake"}]}})));
        assert!(
            matches!(event, Incoming::Diagnostics(published) if published.diagnostics[0].severity == soyeht_protocol::DiagnosticSeverity::Warning)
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

    #[test]
    fn result_collections_and_pending_contexts_are_bounded() {
        let mut client = Client::default();
        client
            .symbols("file:///workspace/main.rs", "symbols:file-1:1")
            .unwrap();
        assert!(client.has_context("symbols:file-1:1"));
        assert!(!client.has_context("symbols:file-2:1"));
        let place = json!({"line":0,"character":0});
        let range = json!({"start":place,"end":place});
        let many = vec![json!({"uri":"file:///a","range":range,"newText":""}); RESULT_LIMIT + 1];
        assert_eq!(locations(&json!(many)).unwrap().len(), RESULT_LIMIT);
        assert!(matches!(
            edits(&json!(many)),
            Err(Error::InvalidPayload("edits"))
        ));
    }

    /// A client that waits for the answers 1 and 2.
    fn waiting() -> Client {
        let mut client = Client::default();
        for context in ["first", "second"] {
            client
                .symbols("file:///workspace/main.rs", context)
                .unwrap();
        }
        client
    }

    #[test]
    fn a_message_that_cannot_be_used_fails_only_the_request_it_answers() {
        let unreadable = |answers| Message::Unreadable {
            answers,
            kind: "too_large",
        };
        for message in [
            unreadable(Some(1)),
            Message::Value(json!({"jsonrpc":"1.0","id":1,"result":[]})),
            Message::Value(json!({"jsonrpc":"2.0","id":1})),
            Message::Value(json!({"jsonrpc":"2.0","id":1,"error":{}})),
        ] {
            let mut client = waiting();
            let incoming = client.read(message);
            assert!(
                matches!(&incoming, Incoming::Failure { call, .. } if call.context == "first"),
                "{incoming:?}"
            );
            assert!(client.has_context("second"));
        }
        for message in [
            unreadable(None),
            Message::Value(json!({"jsonrpc":"2.0","id":9,"result":[]})),
            Message::Value(json!({"jsonrpc":"2.0","id":null,"error":{"code":1,"message":"no"}})),
            Message::Value(json!({"jsonrpc":"2.0","id":"1","result":[]})),
            Message::Value(json!({"jsonrpc":"1.0","id":1,"method":"window/showMessageRequest"})),
        ] {
            let mut client = waiting();
            let incoming = client.read(message);
            assert!(matches!(incoming, Incoming::Skipped(_)), "{incoming:?}");
            assert_eq!(client.pending(), 2);
        }
    }

    #[test]
    fn a_long_error_of_a_server_is_cut() {
        let error = json!({"code":-32001,"message":"é".repeat(ERROR_CHARS + 1)});
        let answer = json!({"jsonrpc":"2.0","id":1,"error":error});
        let incoming = waiting().read(Message::Value(answer));
        let cut = format!("{}…", "é".repeat(ERROR_CHARS - 1));
        assert!(
            matches!(&incoming, Incoming::Failure { code: -32001, message, .. } if *message == cut),
            "{incoming:?}"
        );
    }

    #[test]
    fn forgetting_a_context_frees_its_slot_and_drops_a_late_answer() {
        let mut client = waiting();
        assert!(client.forget_context("first"));
        assert!(!client.forget_context("first"));
        assert_eq!(client.pending(), 1);
        assert!(matches!(
            client.read(Message::Value(json!({"jsonrpc":"2.0","id":1,"result":[]}))),
            Incoming::Skipped("unmatched_answer")
        ));
        assert!(matches!(
            client.read(Message::Value(
                json!({"jsonrpc":"2.0","id":1,"error":{"code":-32001,"message":"late"}})
            )),
            Incoming::Skipped("unmatched_answer")
        ));
    }

    #[test]
    fn remote_failure_keeps_request_identity_for_the_caller() {
        let mut client = Client::default();
        let request = client
            .symbols("file:///workspace/main.rs", "symbols:file-1:1")
            .unwrap();
        let incoming = client.read(Message::Value(json!({
            "jsonrpc":"2.0","id":request["id"],
            "error":{"code":-32001,"message":"index unavailable"}
        })));
        assert!(matches!(
            incoming,
            Incoming::Failure { call, code: -32001, message }
                if call.context == "symbols:file-1:1" && message == "index unavailable"
        ));
    }
}
