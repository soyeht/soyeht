//! The state a harness reports into its terminal (contract 05, section 3.1), with the real
//! supervisor, a real pseudoterminal and a program that stands in for the harness: it has the name
//! of one, writes the sequence of one, and is started by hand from the pane's shell.

use super::{
    terminal_sender::{create_terminal, pane_binding},
    *,
};

/// Says in the file it is given that it reads its input, prints each line as a report, and ends as
/// a harness does or without a word.
const STAND_IN: &str = r#"#!/bin/bash
stty -echo
: > "$1"
while IFS= read -r line; do
  case "$line" in
    die) kill -9 $$ ;;
    *) printf '\033]7501;%s:app=codex\033\\' "$line" ;;
  esac
done
"#;

/// Asks whether its reports are read as Claude Code does at its start, reports only when it is
/// answered, and then keeps what else reaches its input.
const ASKS_FIRST: &str = r#"#!/bin/bash
stty raw -echo
printf '\033]7501;?\007'
if IFS= read -r -t 5 -d $'\a' answer && [ "$answer" = $'\033]7501;?' ]; then
  printf '\033]7501;state=idle:app=claude-code\007'
fi
IFS= read -r -d q rest
printf '%s' "$rest" > "$1"
printf '\033]7501;state=done:app=claude-code\007\033]7501;state=working:app=claude-code\007'
sleep 600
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

/// A pane whose shell answers, so it reads what it is given.
fn scene(rig: &Rig) -> Scene {
    let mut human = rig.client();
    let workspace = create_workspace(&mut human, "Status", &rig.path, "status-workspace");
    let pane = create_terminal(&mut human, &workspace, "status-pane");
    pane_binding(rig, &mut human, &pane, "binding");
    Scene {
        human,
        pane,
        typed: 0,
    }
}

#[test]
fn a_harness_that_asks_first_is_answered_and_gets_nothing_else() {
    let rig = Rig::new();
    let script = rig.path.join("asks-first");
    write_script(&script, ASKS_FIRST);
    let rest = rig.path.join("rest");
    let mut scene = scene(&rig);
    // The shell prints the question itself: an answer would stand at its prompt before the next
    // command. The pause lets the harness's own question be the first of its second.
    scene.type_line("printf '\\033]7501;?\\007'; sleep 2");
    scene.type_line(&format!(
        "bash -c \"exec -a claude bash '{}' '{}'\"",
        script.display(),
        rest.display()
    ));
    let shown = scene.wait_shown("idle", "osc");
    assert_eq!(shown["terminalHarness"]["name"], "Claude");
    scene.type_line("typedq");
    scene.wait_shown("working", "osc");
    assert_eq!(fs::read_to_string(&rest).unwrap(), "typed");
}

#[test]
fn a_harness_started_by_hand_shows_what_it_reports_until_it_leaves_with_no_app_watching() {
    let mut rig = Rig::new();
    let script = rig.path.join("stand-in");
    write_script(&script, STAND_IN);
    // It reads the panes and subscribes to nothing, so no app watches.
    let mut scene = scene(&rig);
    let ready = rig.path.join("ready");
    scene.type_line(&format!(
        "bash -c \"exec -a codex bash '{}' '{}'\"",
        script.display(),
        ready.display()
    ));
    // A line typed before it reads can be taken by the shell that starts it.
    eventually("the stand-in reads its input", || {
        ready
            .exists()
            .then_some(())
            .ok_or_else(|| "not yet".to_owned())
    });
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
