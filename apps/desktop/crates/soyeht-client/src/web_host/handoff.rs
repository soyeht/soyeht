//! Who has a web pane, the person or an agent: the Mac's `WebControlHandoff`, with the cases of
//! `contracts/vectors/web-control.json`. A person's input in a pane an agent has used stops agents
//! from driving it until the person hands it back; in a pane no agent has used there is nothing to
//! hand back.

use super::HostError;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a person does at a web pane that this client hears of. Which of them take the pane, on
/// every system, is `contracts/vectors/person-input.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonInput {
    /// A button of the pointer goes down or comes up on the page.
    Press,
    /// The wheel or two fingers scroll the page.
    Scroll,
    /// A key goes down or comes up.
    Key,
    /// Text reaches the page with no key: an input method or the emoji picker commits it.
    InsertedText,
    /// The pointer passes over the page.
    PointerMove,
    /// Back, forward or reload.
    PaneControl,
    /// The address is pressed or sent.
    Address,
}

impl PersonInput {
    /// Whether it takes the pane from an agent: everything but a pointer passing over.
    pub fn takes_the_pane(self) -> bool {
        self != Self::PointerMove
    }
}

#[derive(Debug, Default)]
pub struct Handoff {
    person: AtomicBool,
    used: AtomicBool,
}

impl Handoff {
    /// The engine says an agent drives the pane (`web.agent_driving`): a page made after the
    /// agent's last command learns of the use here.
    pub fn note_agent_driving(&self) {
        self.used.store(true, Ordering::Release);
    }

    /// The person's `input`, which takes the pane when it is one that does.
    pub fn note(&self, input: PersonInput) {
        if input.takes_the_pane() {
            self.note_person();
        }
    }

    /// The person pressed, scrolled or typed in the page.
    pub fn note_person(&self) {
        if self.used.load(Ordering::Acquire) {
            self.person.store(true, Ordering::Release);
        }
    }

    /// The person gives the pane back to the agents.
    pub fn hand_back(&self) {
        self.person.store(false, Ordering::Release);
    }

    pub fn person_has_control(&self) -> bool {
        self.person.load(Ordering::Acquire)
    }

    /// An agent may start a command: refused while the person has the pane.
    pub fn agent_may_drive(&self) -> Result<(), HostError> {
        if self.person_has_control() {
            return Err(Self::took_over());
        }
        self.used.store(true, Ordering::Release);
        Ok(())
    }

    /// The error of a command that finds the person has the pane.
    pub fn took_over() -> HostError {
        HostError::HumanTookOver("A person has control of this web pane. Wait for hand-back.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{testing::cases, web_host::access};
    use serde_json::json;
    use soyeht_protocol::WebCommandKind;

    #[test]
    fn what_a_person_does_takes_the_pane_as_the_vector_says() {
        let all = cases("person-input", "inputs");
        assert!(!all.is_empty());
        for case in all {
            let name = case["input"].as_str().unwrap();
            let heard = match name {
                "press" => Some(PersonInput::Press),
                "scroll" => Some(PersonInput::Scroll),
                "key" => Some(PersonInput::Key),
                "insertedText" => Some(PersonInput::InsertedText),
                "pointerMove" => Some(PersonInput::PointerMove),
                "paneControl" => Some(PersonInput::PaneControl),
                "address" => Some(PersonInput::Address),
                // The page gets none of these on Linux, and the program hears none on Windows.
                "gesture" | "drop" | "menuBarEdit" | "menuBarUndo" => None,
                other => panic!("unknown input {other}"),
            };
            let taken = heard.is_some_and(|input| {
                let handoff = Handoff::default();
                handoff.note_agent_driving();
                handoff.note(input);
                handoff.person_has_control()
            });
            assert_eq!(case["linux"], json!(taken), "{name} on Linux");
            // The program's own controls are the same code on Windows; what the page's window
            // takes is heard there only in part.
            match heard {
                Some(PersonInput::PaneControl | PersonInput::Address) => {
                    assert_eq!(case["windows"], json!(taken), "{name} on Windows");
                }
                _ => assert!(
                    case["windows"] == json!("gap") || case["windows"] == json!(false),
                    "{name} on Windows"
                ),
            }
        }
    }

    #[test]
    fn the_pane_changes_hands_as_the_vector_says() {
        let all = cases("web-control", "cases");
        assert!(!all.is_empty());
        for case in all {
            let handoff = Handoff::default();
            for (index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
                let what = format!("{} at step {index}", case["name"]);
                match step["step"].as_str().unwrap() {
                    "agent" => {
                        let wanted = step["admitted"].as_bool().unwrap();
                        let expected = if wanted {
                            Ok(())
                        } else {
                            Err(Handoff::took_over())
                        };
                        assert_eq!(handoff.agent_may_drive(), expected, "{what}");
                    }
                    "driving" => handoff.note_agent_driving(),
                    "background" => {
                        // As the host does it: only an agent's command asks the hand-off.
                        let note = json!({
                            "action": "reload",
                            "_soyehtAccess": { "session": "human", "background": true },
                        });
                        let access = access(&WebCommandKind::Navigate, &note, false).unwrap();
                        let admitted = !access.is_agents() || handoff.agent_may_drive().is_ok();
                        assert_eq!(admitted, step["admitted"].as_bool().unwrap(), "{what}");
                    }
                    "person" => handoff.note_person(),
                    "handBack" => handoff.hand_back(),
                    other => panic!("{what}: unknown step {other}"),
                }
                assert_eq!(
                    handoff.person_has_control(),
                    step["personHasControl"].as_bool().unwrap(),
                    "{what}"
                );
            }
        }
    }
}
