//! A conversation kept in a server (OpenCode): listed by running the program Soyeht launched in
//! the pane, only while that process runs, and less and less often while it fails.

use super::*;
use soyeht_pane_state::HarnessIdentity;
use soyeht_protocol::{PaneState, limits::RENDERED_VIEW_IDLE_POLL_MS};

const CHOSEN: &str = "ses_0190aaaabbbbccccddddeeeeff";

/// A page of the server with one message of the person.
const PAGE: &str = r#"{"data":[{"id":"msg_1","type":"user","text":"hello"}],"cursor":{}}"#;

/// The rig's pane running `registry.opencode`, whose program is a script that counts its runs in
/// `runs` and then does `answer`. The engine has its supervisor.
struct Served {
    rig: Rig,
    program: PathBuf,
    runs: PathBuf,
}

impl Served {
    fn new(answer: &str) -> Self {
        let mut rig = Rig::new(false);
        rig.core
            .link_supervisor(Box::new(crate::ports::testing::FakeSupervisor::default()));
        let folder = rig.home.clone();
        let (program, runs) = (folder.join("opencode"), folder.join("runs"));
        crate::test_paths::write_program(
            &program,
            &format!("#!/bin/sh\necho \"$*\" >> '{}'\n{answer}\n", runs.display()),
        );
        let stored = &rig.core.panes[&rig.pane].stored;
        let mut session =
            TerminalHarnessSession::for_test(&stored.instance_key, stored.pane.generation, CHOSEN);
        session.harness = HarnessIdentity::known("registry.opencode", None).unwrap();
        session.spawn.argv = vec![program.to_str().unwrap().to_owned()];
        rig.core
            .terminal_harnesses
            .insert(rig.pane.clone(), session);
        Self { rig, program, runs }
    }

    fn listing() -> Self {
        Self::new(&format!("echo '{PAGE}'"))
    }

    fn runs(&self) -> usize {
        std::fs::read_to_string(&self.runs).map_or(0, |runs| runs.lines().count())
    }

    /// The pane's process ends, as the engine learns it from the supervisor.
    fn process_ends(&mut self) {
        let pane = self.rig.core.panes.get_mut(&self.rig.pane).unwrap();
        pane.stored.pane.state = PaneState::Dead;
    }
}

#[test]
fn a_served_conversation_is_listed_by_the_program_of_the_pane_for_its_session() {
    let mut served = Served::listing();
    let page = served.rig.read(None).unwrap();
    assert_eq!(page["harness"], "registry.opencode");
    assert_eq!(page["state"], "live");
    assert_eq!(page["items"][0]["text"], "hello");
    assert_eq!(served.runs(), 1);
    assert_eq!(
        std::fs::read_to_string(&served.runs).unwrap().trim(),
        format!("api GET /api/session/{CHOSEN}/message?limit=30&order=desc")
    );
    // A look is a process: the next one is not before twice the poll interval of a file.
    served.rig.advance(interval());
    served.rig.read(None).unwrap();
    assert_eq!(served.runs(), 1);
    served.rig.advance(interval());
    served.rig.read(None).unwrap();
    assert_eq!(served.runs(), 2);
}

#[test]
fn a_served_conversation_is_not_listed_once_the_panes_process_is_gone() {
    let mut served = Served::listing();
    served.rig.read(None).unwrap();
    served.process_ends();
    served.rig.advance(RENDERED_VIEW_IDLE_POLL_MS as i64);
    // What was read stays, and neither a read nor the tick runs the program again.
    assert_eq!(served.rig.live_items(), 1);
    advance(&mut served.rig.core).unwrap();
    assert_eq!(served.runs(), 1);
    // Once the engine lets the view go there is nothing to read it again from.
    served.rig.advance((RENDERED_VIEW_WATCH_SEC as i64) * 1000);
    advance(&mut served.rig.core).unwrap();
    let page = served.rig.read(None).unwrap();
    assert_eq!(page["state"], "pending");
    assert_eq!(page["items"], json!([]));
    assert_eq!(served.runs(), 1);
}

#[test]
fn an_engine_with_no_supervisor_does_not_know_the_process_runs_and_lists_nothing() {
    let mut served = Served::listing();
    served.rig.core.ptyd = None;
    assert_eq!(served.rig.read(None).unwrap()["state"], "pending");
    advance(&mut served.rig.core).unwrap();
    assert_eq!(served.runs(), 0);
}

#[test]
fn a_program_that_keeps_failing_is_unreadable_and_run_less_and_less_often() {
    // As an older program that has no such command.
    let mut served = Served::new("echo 'unknown command' >&2; exit 1");
    assert_eq!(served.rig.read(None).unwrap()["state"], "unreadable");
    let idle = RENDERED_VIEW_IDLE_POLL_MS as i64;
    // The wait after a failure is twice the idle interval, then twice that.
    for (wait, runs) in [(idle, 1), (idle, 2), (idle * 3, 2), (idle, 3)] {
        served.rig.advance(wait);
        assert_eq!(served.rig.read(None).unwrap()["state"], "unreadable");
        assert_eq!(served.runs(), runs, "after {wait} ms more");
    }
}

#[test]
fn a_program_that_is_not_there_any_more_makes_the_view_unreadable_not_pending() {
    let mut served = Served::listing();
    std::fs::remove_file(&served.program).unwrap();
    assert_eq!(served.rig.read(None).unwrap()["state"], "unreadable");
}
