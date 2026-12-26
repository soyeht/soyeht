//! How a person's message is typed into a terminal pane (contract 28, section 5): the one rule of
//! the engine (`pane.view.say`) and of the Rust clients, held to the other clients' by
//! `contracts/vectors/rendered-input.json`.

use crate::client_policy::{RENDERED_INPUT_PASTE_END, RENDERED_INPUT_PASTE_START};

/// What `text` is typed as: line breaks become LF, every other control character but tab is left
/// out (so no text ends the paste or presses a key) and the blanks at both ends go. `None` when
/// nothing is left.
pub fn message(text: &str) -> Option<String> {
    let lines = text.replace("\r\n", "\n").replace('\r', "\n");
    let clean: String = lines
        .chars()
        .filter(|character| matches!(character, '\n' | '\t') || !character.is_control())
        .collect();
    let message = clean.trim();
    (!message.is_empty()).then(|| message.to_owned())
}

/// What is pasted for `text`, before the Enter that submits it (`RENDERED_INPUT_SUBMIT`): a
/// bracketed paste of its [`message`].
pub fn paste(text: &str) -> Option<String> {
    message(text).map(|message| {
        [
            RENDERED_INPUT_PASTE_START,
            &message,
            RENDERED_INPUT_PASTE_END,
        ]
        .concat()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client_policy::RENDERED_INPUT_SUBMIT;
    use serde_json::Value;

    #[test]
    fn a_message_is_typed_as_the_shared_cases_say() {
        let vectors: Value = serde_json::from_str(include_str!(
            "../../../contracts/vectors/rendered-input.json"
        ))
        .unwrap();
        for case in vectors["cases"].as_array().unwrap() {
            let typed =
                paste(case["text"].as_str().unwrap()).map(|pasted| pasted + RENDERED_INPUT_SUBMIT);
            assert_eq!(typed.as_deref(), case["typed"].as_str(), "{}", case["name"]);
        }
    }
}
