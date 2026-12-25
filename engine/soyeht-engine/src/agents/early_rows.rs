//! The transcript rows of prompts that were written before the prompt's own turn: while it waited
//! for sign-in (`sign_in`), or in the commit of a switch whose package carried it (`carried`).
//!
//! Such a prompt can still be in the queue, so the engine remembers its rows until it starts, is
//! answered or is removed. It then writes no second row, and a package that hands the conversation
//! to a new session leaves the rows out (`handover`): there they would read as a message that was
//! delivered and not answered, and the prompt would run once more from the queue.

use super::{Changes, state::State, transcript};
use crate::errors::Result;
use serde::{Deserialize, Serialize};
use soyeht_protocol::PromptItem;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Written {
    /// The `localId` of each row: a long prompt has more than one.
    rows: Vec<String>,
    /// The notice that explains the wait for sign-in stands after the rows.
    #[serde(default)]
    explained: bool,
}

/// What is written of each prompt, by the prompt's id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Stored")]
pub(crate) struct EarlyRows(BTreeMap<String, Written>);

#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    Rows(BTreeMap<String, Written>),
    /// A state stored before the rows had ids: the prompts written while they waited for sign-in,
    /// each with its notice.
    Prompts(BTreeSet<String>),
}

impl From<Stored> for EarlyRows {
    fn from(stored: Stored) -> Self {
        Self(match stored {
            Stored::Rows(rows) => rows,
            Stored::Prompts(ids) => ids
                .into_iter()
                .map(|id| {
                    let written = Written {
                        rows: Vec::new(),
                        explained: true,
                    };
                    (id, written)
                })
                .collect(),
        })
    }
}

impl EarlyRows {
    /// Forgets the prompt `id`. Whether the transcript held it.
    pub(super) fn forget(&mut self, id: &str) -> bool {
        self.0.remove(id).is_some()
    }

    pub(super) fn is_explained(&self, id: &str) -> bool {
        self.0.get(id).is_some_and(|written| written.explained)
    }

    pub(super) fn explain(&mut self, id: &str) {
        if let Some(written) = self.0.get_mut(id) {
            written.explained = true;
        }
    }

    /// The rows of the prompts of `queue`.
    pub(super) fn of<'a>(
        &'a self,
        queue: impl IntoIterator<Item = &'a PromptItem>,
    ) -> BTreeSet<&'a str> {
        queue
            .into_iter()
            .filter_map(|prompt| self.0.get(&prompt.prompt_id))
            .flat_map(|written| written.rows.iter().map(String::as_str))
            .collect()
    }

    #[cfg(test)]
    pub(super) fn holds(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }
}

/// Writes `prompt` to the transcript before its turn, unless it is there.
pub(super) fn write(
    state: &mut State,
    generation: u32,
    prompt: &PromptItem,
    changes: &mut Changes,
) -> Result<()> {
    if state.early_rows.0.contains_key(&prompt.prompt_id) {
        return Ok(());
    }
    let before = changes.messages.len();
    transcript::user_prompt(state, generation, prompt, changes)?;
    let written = Written {
        rows: changes
            .messages
            .iter()
            .skip(before)
            .map(|row| row.local_id.clone())
            .collect(),
        explained: false,
    };
    state.early_rows.0.insert(prompt.prompt_id.clone(), written);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_state_stored_before_rows_had_ids_still_says_which_prompts_are_written() {
        let read: EarlyRows = serde_json::from_value(json!(["one", "two"])).unwrap();
        assert!(read.holds("one") && read.is_explained("two") && !read.holds("three"));
        let again: EarlyRows =
            serde_json::from_value(serde_json::to_value(&read).unwrap()).unwrap();
        assert_eq!(again, read);
        let none: EarlyRows = serde_json::from_value(json!([])).unwrap();
        assert_eq!(none, EarlyRows::default());
    }
}
