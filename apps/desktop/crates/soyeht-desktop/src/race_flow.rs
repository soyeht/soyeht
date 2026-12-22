//! What the window keeps of a harness race (contract 30): the choices of the popover the send
//! button's secondary click opens, and the pane whose "Keep this one" waits for an answer. The
//! rules are `soyeht_client::race`; what the person's choices send is in `agent_actions`.

use soyeht_client::race;

/// What the open race popover has chosen so far: the prompt it was opened on, and the harnesses.
struct Draft {
    pane_id: String,
    prompt: String,
    chosen: Vec<String>,
}

#[derive(Default)]
pub struct RaceUi {
    draft: Option<Draft>,
    keeping: Option<String>,
}

impl RaceUi {
    /// The popover of `pane_id` has just opened on `prompt`.
    pub fn begin(&mut self, pane_id: &str, prompt: String) {
        self.draft = Some(Draft {
            pane_id: pane_id.to_owned(),
            prompt,
            chosen: Vec::new(),
        });
    }

    /// The prompt and the harnesses chosen in the open popover of `pane_id`.
    pub fn choices(&self, pane_id: &str) -> Option<(&str, &[String])> {
        let draft = self
            .draft
            .as_ref()
            .filter(|draft| draft.pane_id == pane_id)?;
        Some((&draft.prompt, &draft.chosen))
    }

    /// A harness of the list was picked or put back. One past the most a race takes is refused.
    pub fn toggle(&mut self, harness: &str) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if let Some(at) = draft.chosen.iter().position(|chosen| chosen == harness) {
            draft.chosen.remove(at);
        } else if draft.chosen.len() < race::most_harnesses() {
            draft.chosen.push(harness.to_owned());
        }
    }

    pub fn end(&mut self) {
        self.draft = None;
    }

    /// "Keep this one" on `pane_id` waits for the person's answer.
    pub fn ask_keep(&mut self, pane_id: &str) {
        self.keeping = Some(pane_id.to_owned());
    }

    pub fn is_asking_about(&self, pane_id: &str) -> bool {
        self.keeping.as_deref() == Some(pane_id)
    }

    pub fn answered(&mut self) {
        self.keeping = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_race_takes_the_most_harnesses_and_a_second_pick_puts_one_back() {
        let mut ui = RaceUi::default();
        ui.begin("p", "Fix it".into());
        for harness in ["a", "b", "c", "d", "e"] {
            ui.toggle(harness);
        }
        let (prompt, chosen) = ui.choices("p").unwrap();
        assert_eq!((prompt, chosen.len()), ("Fix it", race::most_harnesses()));
        assert!(!chosen.contains(&"e".to_owned()));
        ui.toggle("b");
        assert_eq!(ui.choices("p").unwrap().1, ["a", "c", "d"]);
        assert!(ui.choices("other").is_none());
        ui.end();
        assert!(ui.choices("p").is_none());
    }
}
