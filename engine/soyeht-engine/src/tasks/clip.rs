//! How a prompt the engine writes for an agent cuts a text that does not fit, and says so.

use soyeht_protocol::limits;

/// The room a prompt gives to one line or field written by a person or an agent, as a share of
/// the prompt limit, so the fixed frame stays far below it.
pub(super) const FIELD_BYTES: usize = limits::PROMPT_BYTES / 16;
pub(super) const DESCRIPTION_BYTES: usize = limits::PROMPT_BYTES / 4;
/// The mark that ends a text cut to fit, so the reader knows there is more than it was given.
pub(crate) const TRUNCATED: &str = "... [truncated]";

/// `text` cut on a character boundary to at most `limit` bytes.
pub(super) fn bounded(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// `text` cut on a character boundary to at most `limit` bytes, ending in [`TRUNCATED`] when cut.
pub(crate) fn clipped(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.into();
    }
    let kept = bounded(text, limit.saturating_sub(TRUNCATED.len()));
    format!("{kept}{TRUNCATED}")
}
