//! Text typed in the editor.

use super::Client;
use serde_json::{Value, json};

impl Client {
    /// Types `text` at `column` of the first line of a file, given the reply that opened it or the
    /// one of the edit before; returns the reply, whose revision the next edit needs.
    pub fn type_text(&mut self, file: &Value, column: u32, text: &str) -> Value {
        let at = json!({"line":0,"column":column});
        self.call(
            "file.write",
            json!({
                "fileId":file["file"]["fileId"],"baseRevision":file["file"]["revision"],
                "author":{"actor":{"role":"human_local","client":"runtime-test"},"name":"you"},
                "edits":[{"range":{"start":at,"end":at},"text":text}],
                "idempotencyKey":format!("typed-{column}")
            }),
        )
    }
}
