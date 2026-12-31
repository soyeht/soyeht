//! Who has a web pane, the person or an agent: the Mac's `WebControlHandoff`, with the cases of
//! `contracts/vectors/web-control.json`. A person's input in a pane an agent has used stops agents
//! from driving it until the person hands it back; in a pane no agent has used there is nothing to
//! hand back.

use super::HostError;
use std::sync::atomic::{AtomicBool, Ordering};

/// Declares [`PersonInput`] and, for the test of the vector, the list of every kind: a kind
/// cannot be left out of the walk.
macro_rules! person_inputs {
    ($($(#[$doc:meta])* $kind:ident,)+) => {
        /// What a person does at a web pane that this client hears of. Which of them take the
        /// pane, on every system, is `contracts/vectors/person-input.json`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum PersonInput {
            $($(#[$doc])* $kind,)+
        }

        #[cfg(test)]
        impl PersonInput {
            const ALL: &[Self] = &[$(Self::$kind,)+];
        }
    };
}

person_inputs! {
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
    /// The page is a window of its own (Windows) and says the person is in it: it took the
    /// keyboard by itself, or heard a key held with Ctrl or Alt or one that types no character.
    PageWindow,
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

    /// The person's `input`, which takes the pane when it is one that does and an agent has used
    /// the pane. Returns whether the person just gained control.
    pub fn note(&self, input: PersonInput) -> bool {
        input.takes_the_pane()
            && self.used.load(Ordering::Acquire)
            && !self.person.swap(true, Ordering::AcqRel)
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

    /// The rows of the vector a kind of input answers for: a new kind does not compile until it
    /// has them.
    fn rows_of(input: PersonInput) -> &'static [&'static str] {
        use PersonInput as Kind;
        match input {
            Kind::Press => &["press"],
            Kind::Scroll => &["scroll"],
            Kind::Key => &["key"],
            Kind::InsertedText => &["insertedText"],
            Kind::PointerMove => &["pointerMove"],
            Kind::PaneControl => &["paneControl"],
            Kind::Address => &["address"],
            // What the Windows page's own window hears of the person.
            Kind::PageWindow => &["press", "key"],
        }
    }

    fn takes(input: PersonInput) -> bool {
        let handoff = Handoff::default();
        handoff.note_agent_driving();
        handoff.note(input);
        handoff.person_has_control()
    }

    #[test]
    fn what_a_person_does_takes_the_pane_as_the_vector_says() {
        let all = cases("person-input", "inputs");
        for kind in PersonInput::ALL {
            for row in rows_of(*kind) {
                assert!(all.iter().any(|case| case["input"] == *row), "{kind:?}");
            }
        }
        for case in &all {
            let name = case["input"].as_str().unwrap();
            let heard: Vec<PersonInput> = PersonInput::ALL
                .iter()
                .copied()
                .filter(|kind| rows_of(*kind).contains(&name))
                .collect();
            // The page gets none of the other rows on Linux, and the program hears none of them
            // on Windows.
            assert!(
                !heard.is_empty()
                    || ["gesture", "drop", "menuBarEdit", "menuBarUndo"].contains(&name),
                "unknown input {name}"
            );
            let linux = heard
                .iter()
                .any(|kind| *kind != PersonInput::PageWindow && takes(*kind));
            assert_eq!(case["linux"], json!(linux), "{name} on Linux");
            let windows = if heard.contains(&PersonInput::PageWindow) {
                // Only what the page's window reports is heard there.
                json!("partial")
            } else {
                match name {
                    // The program's own controls are the same code on Windows.
                    "paneControl" | "address" => json!(linux),
                    "pointerMove" | "menuBarEdit" | "menuBarUndo" => json!(false),
                    _ => json!("gap"),
                }
            };
            assert_eq!(case["windows"], windows, "{name} on Windows");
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
                    "person" => {
                        handoff.note(PersonInput::Press);
                    }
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

    #[test]
    fn note_reports_only_the_transition_to_person_control() {
        let handoff = Handoff::default();
        assert!(!handoff.note(PersonInput::Press));
        handoff.note_agent_driving();
        assert!(!handoff.note(PersonInput::PointerMove));
        assert!(handoff.note(PersonInput::Press));
        assert!(!handoff.note(PersonInput::Key));
        handoff.hand_back();
        assert!(handoff.note(PersonInput::Scroll));
    }
}
