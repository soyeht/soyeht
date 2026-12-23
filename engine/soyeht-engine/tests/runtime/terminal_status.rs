//! The state a harness reports into its terminal (contract 05, section 3.1), with the real
//! supervisor, a real pseudoterminal and a program that stands in for the harness: it has the name
//! of one, writes the sequence of one, and is started by hand from the pane's shell.

use super::{
    terminal_sender::{create_terminal, pane_binding},
    *,
};

/// Prints each line it is given as a report, and ends as a harness does or without a word.
const STAND_IN: &str = r#"#!/bin/bash
stty -echo
while IFS= read -r line; do
  case "$line" in
    die) kill -9 $$ ;;
    *) printf '\033]7501;%s:app=codex\033\\' "$line" ;;
  esac
done
"#;

struct Scene {
    human: Client,
    pane: String,
    typed: u32,
}

impl Scene {
    fn type_line(&mut self, line: &str) {
        self.typed += 1;
        self.human.call(
            "pane.input",
            json!({"paneId":self.pane,"bytes":STANDARD.encode(format!("{line}\n")),
                "idempotencyKey":format!("typed-{}", self.typed)}),
        );
    }

    /// Waits until the pane shows `state` from `source`, and returns the pane.
    fn wait_shown(&mut self, state: &str, source: &str) -> Value {
        eventually("the pane shows what its harness reported", || {
            let pane = self.human.pane(&self.pane);
            if pane["state"] == state && pane["source"] == source {
                Ok(pane)
            } else {
                Err(pane.to_string())
            }
        })
    }
}

#[test]
fn a_harness_started_by_hand_shows_what_it_reports_until_it_leaves_with_no_app_watching() {
    let mut rig = Rig::new();
    let script = rig.path.join("stand-in");
    write_script(&script, STAND_IN);
    // It reads the panes and subscribes to nothing, so no app watches.
    let mut human = rig.client();
    let workspace = create_workspace(&mut human, "Status", &rig.path, "status-workspace");
    let pane = create_terminal(&mut human, &workspace, "status-pane");
    // The shell answers, so it reads what it is given.
    pane_binding(&rig, &mut human, &pane, "binding");
    let mut scene = Scene {
        human,
        pane,
        typed: 0,
    };
    let start = format!("bash -c \"exec -a codex bash '{}'\"", script.display());

    scene.type_line(&start);
    scene.type_line("state=working");
    let shown = scene.wait_shown("working", "osc");
    assert_eq!(shown["phrase"], "Working");
    assert_eq!(shown["terminalHarness"]["name"], "Codex");
    scene.type_line("state=blocked:kind=permission:id=startup/hooks:msg=c2VjcmV0");
    let shown = scene.wait_shown("waiting_for_you", "osc");
    assert_eq!(shown["phrase"], "Asks for permission");
    scene.type_line("state=clear:id=startup/hooks");
    scene.wait_shown("working", "osc");

    // The engine goes and comes back: what it only catches up on is not shown, what is told from
    // then on is.
    rig.kill_engine();
    rig.start();
    scene.human = rig.client();
    let shown = scene.wait_shown("unknown", "none");
    assert_eq!(shown["phrase"], "Shell active");
    scene.type_line("state=idle");
    scene.wait_shown("idle", "osc");

    // Killed, it says nothing more: the shell's prompt makes the pane be read.
    scene.type_line("die");
    let shown = scene.wait_shown("unknown", "none");
    assert_eq!(shown["confidence"], 0.0);
}
