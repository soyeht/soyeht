//! Starting an avatar pane's conversation over (`pane.session.reset`): where it is offered and
//! the question asked first. The cases are `contracts/vectors/pane-reset.json`, which the Mac
//! client passes too (`PaneResetPolicy`).

use crate::pane_close::Closing;
use soyeht_protocol::PaneMode;

/// The words of the menu item that asks for it.
pub const ACTION: &str = "New conversation";

/// The question asked first: nothing brings the conversation back.
pub fn confirmation() -> Closing {
    Closing::Confirm {
        title: "Start a new conversation?".to_owned(),
        message: "This conversation is deleted and cannot be brought back. A running turn is \
                  stopped and waiting messages are dropped."
            .to_owned(),
        confirm_title: ACTION.to_owned(),
    }
}

/// Only the avatar's pane: it is given its persona again, while another agent pane's
/// instructions were messages of the conversation that would go.
pub fn offered(mode: &PaneMode, avatar: bool) -> bool {
    *mode == PaneMode::Agent && avatar
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cases, text, vector};

    #[test]
    fn the_conversation_starts_over_as_the_vector_says() {
        let shared = vector("pane-reset");
        assert_eq!(ACTION, text(&shared["action"]));
        let confirm = &shared["confirm"];
        assert_eq!(
            confirmation(),
            Closing::Confirm {
                title: text(&confirm["title"]).to_owned(),
                message: text(&confirm["message"]).to_owned(),
                confirm_title: text(&confirm["confirmTitle"]).to_owned(),
            }
        );
        for case in cases("pane-reset", "offered") {
            let mode: PaneMode = serde_json::from_value(case["mode"].clone()).unwrap();
            let avatar = case["avatar"].as_bool().unwrap();
            assert_eq!(
                Some(offered(&mode, avatar)),
                case["offered"].as_bool(),
                "{}",
                case["name"]
            );
        }
    }
}
