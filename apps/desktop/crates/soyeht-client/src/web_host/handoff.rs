//! Who has a web pane, the person or an agent: the Mac's `WebControlHandoff`, with the cases of
//! `contracts/vectors/web-control.json`. A person's input in a pane an agent has used stops agents
//! from driving it until the person hands it back; in a pane no agent has used there is nothing to
//! hand back.

use super::HostError;
use std::sync::atomic::{AtomicBool, Ordering};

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
