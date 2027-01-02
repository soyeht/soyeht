//! What a language server says. One message that cannot be read, or that nobody asked for, is passed
//! over: only the request it answers fails, and the server goes on.

use super::state::Server;
use crate::errors::{self, Result};
use serde_json::{Value, json};
use soyeht_lsp::{Incoming, Position, Publication, Range, RequestKind};
use soyeht_platform::log::Line;
use soyeht_protocol::{FileDiagnostic, LspState, TextPosition, TextRange, event, limits};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct DiagnosticUpdate {
    pub file_id: String,
    pub revision: u64,
    pub items: Vec<FileDiagnostic>,
}

impl Server {
    pub fn accept(&mut self, bytes: &[u8]) -> Result<Vec<DiagnosticUpdate>> {
        let messages = self.decoder.push(bytes).map_err(errors::lsp)?;
        let mut updates = Vec::new();
        for message in messages {
            match self.client.read(message) {
                Incoming::Response { call, result } => {
                    if call.kind == RequestKind::Initialize {
                        self.state = LspState::Ready;
                        self.detail = None;
                        self.request_sent_ms.remove("initialize");
                    } else if self.requests.contains_key(&call.context) {
                        self.save_completed(call.context, call.kind, result, None, false);
                    }
                }
                Incoming::Failure {
                    call,
                    code,
                    message,
                } => {
                    let told = format!("Language server error {code}: {message}");
                    if call.kind == RequestKind::Initialize {
                        self.request_sent_ms.remove("initialize");
                        // It will not become ready.
                        return Err(errors::lsp(soyeht_lsp::Error::Refused(told)));
                    }
                    if self.requests.contains_key(&call.context) {
                        let transient = !is_permanent_failure(code);
                        self.save_completed(
                            call.context,
                            call.kind,
                            Value::Null,
                            Some(told),
                            transient,
                        );
                    }
                }
                Incoming::Diagnostics(published) => {
                    updates.extend(self.published(published)?);
                }
                Incoming::Notification { .. } => {}
                Incoming::Skipped(kind) => {
                    if self.skipped.fail(kind) {
                        Line::new("engine.lsp_message_skipped")
                            .field("workspaceId", &self.workspace_id)
                            .field("kind", kind)
                            .field("attempts", self.skipped.attempts())
                            .emit();
                    }
                }
            }
        }
        Ok(updates)
    }

    fn published(&mut self, published: Publication) -> Result<Option<DiagnosticUpdate>> {
        let Some(document) = self.documents.get(&published.uri).or_else(|| {
            self.documents
                .iter()
                .find(|(uri, _)| super::uri::same_uri(uri, &published.uri))
                .map(|(_, document)| document)
        }) else {
            return Ok(None);
        };
        if self.state != LspState::Ready || document.generation != self.generation {
            // This server was not told of the file yet: it read the text of the disk.
            return Ok(None);
        }
        if published
            .version
            .is_some_and(|version| i64::try_from(document.revision).is_ok_and(|rev| version < rev))
        {
            return Ok(None);
        }
        let (file_id, revision) = (document.file_id.clone(), document.revision);
        let items = published.diagnostics.into_iter().map(wire_diagnostic);
        let (items, unsent) = bounded_diagnostics(&file_id, revision, items.collect())?;
        // A server says the same again after each edit: a line for each change, not for each time.
        let lost = (published.omitted + unsent, published.unreadable);
        let before = if lost == (0, 0) {
            self.lost_diagnostics.remove(&file_id)
        } else {
            self.lost_diagnostics.insert(file_id.clone(), lost)
        };
        if before.unwrap_or_default() != lost {
            Line::new("engine.lsp_diagnostics_truncated")
                .field("fileId", &file_id)
                .field("omitted", lost.0)
                .field("unreadable", lost.1)
                .emit();
        }
        self.diagnostics.insert(file_id.clone(), items.clone());
        Ok(Some(DiagnosticUpdate {
            file_id,
            revision,
            items,
        }))
    }
}

/// JSON-RPC invalid request, unknown method, and invalid parameters cannot change for the same text.
fn is_permanent_failure(code: i64) -> bool {
    matches!(code, -32602..=-32600)
}

fn wire_diagnostic(value: soyeht_lsp::Diagnostic) -> FileDiagnostic {
    FileDiagnostic {
        diagnostic_id: Uuid::new_v4().to_string(),
        range: wire_range(value.range),
        severity: value.severity,
        message: value.message,
        source: value.source,
    }
}

pub(super) fn wire_range(value: Range) -> TextRange {
    TextRange {
        start: wire_position(value.start),
        end: wire_position(value.end),
    }
}

fn wire_position(value: Position) -> TextPosition {
    TextPosition {
        line: value.line,
        column: value.character,
    }
}

pub(super) fn diagnostic_events(updates: Vec<DiagnosticUpdate>) -> Vec<(String, Value)> {
    updates
        .into_iter()
        .map(|update| {
            (
                event::LSP_DIAGNOSTICS.into(),
                json!({"fileId":update.file_id,"revision":update.revision.to_string(),"items":update.items}),
            )
        })
        .collect()
}

pub(super) fn bounded_diagnostics(
    file_id: &str,
    revision: u64,
    items: Vec<FileDiagnostic>,
) -> Result<(Vec<FileDiagnostic>, usize)> {
    let total = items.len();
    let mut bounded = Vec::new();
    let mut bytes = serde_json::to_vec(&json!({
        "fileId":file_id,
        "revision":revision.to_string(),
        "items":[]
    }))
    .map_err(|_| errors::internal("Language diagnostics serialization failed"))?
    .len();
    for item in items {
        let size = serde_json::to_vec(&item)
            .map_err(|_| errors::internal("Language diagnostics serialization failed"))?
            .len()
            .saturating_add(1);
        if bytes.saturating_add(size) > limits::JSON_BYTES.saturating_sub(1024) {
            break;
        }
        bytes = bytes.saturating_add(size);
        bounded.push(item);
    }
    let omitted = total.saturating_sub(bounded.len());
    Ok((bounded, omitted))
}

#[cfg(test)]
mod tests;
