//! A conversation kept in a server (OpenCode): listed by running the program Soyeht launched in
//! the pane, only while that process runs, and less and less often while it fails.

use super::*;
use soyeht_pane_state::HarnessIdentity;
use soyeht_protocol::{
    PaneState,
    limits::{RENDERED_VIEW_IDLE_POLL_MS, RENDERED_VIEW_SERVED_IDLE_MS},
};

const CHOSEN: &str = "ses_0190aaaabbbbccccddddeeeeff";

/// A page of the server with one message of the person.
const PAGE: &str = r#"{"data":[{"id":"msg_1","type":"user","text":"hello"}],"cursor":{}}"#;

/// The rig's pane running `registry.opencode`, whose program is a script that counts its runs in
/// `runs` and then does `answer`. The engine has its supervisor.
struct Served {
    rig: Rig,
    program: PathBuf,
    runs: PathBuf,
    /// The folder the pane's harness was started in.
    work: PathBuf,
}

fn served_idle() -> i64 {
    RENDERED_VIEW_SERVED_IDLE_MS as i64
}

impl Served {
    fn new(answer: &str) -> Self {
        let mut rig = Rig::new(false);
        rig.core
            .link_supervisor(Box::new(crate::ports::testing::FakeSupervisor::default()));
        let folder = rig.home.clone();
        let (program, runs) = (folder.join("opencode"), folder.join("runs"));
        let work = folder.join("work");
        std::fs::create_dir(&work).unwrap();
        crate::test_paths::write_program(
            &program,
            &format!(
                "#!/bin/sh\necho \"$*\" >> '{}'\ntouch ran-here\n{answer}\n",
                runs.display()
            ),
        );
        let stored = &rig.core.panes[&rig.pane].stored;
        let mut session =
            TerminalHarnessSession::for_test(&stored.instance_key, stored.pane.generation, CHOSEN);
        session.harness = HarnessIdentity::known("registry.opencode", None).unwrap();
        session.spawn.argv = vec![program.to_str().unwrap().to_owned()];
        session.spawn.cwd = work.to_str().unwrap().to_owned();
        rig.core
            .terminal_harnesses
            .insert(rig.pane.clone(), session);
        Self {
            rig,
            program,
            runs,
            work,
        }
    }

    fn listing() -> Self {
        Self::new(&format!("echo '{PAGE}'"))
    }

    fn runs(&self) -> usize {
        std::fs::read_to_string(&self.runs).map_or(0, |runs| runs.lines().count())
    }

    /// The state a client that reads the pane is answered with. A read lists nothing itself.
    fn read(&mut self) -> Value {
        self.rig.read(None).unwrap()
    }

    /// A client reads the pane and the tick runs, as after any request.
    fn follow(&mut self) -> Value {
        self.read();
        advance(&mut self.rig.core).unwrap();
        self.read()
    }

    /// The pane writes `bytes` to its terminal.
    fn writes(&mut self, bytes: &[u8]) {
        let pane = self.rig.core.panes.get_mut(&self.rig.pane).unwrap();
        let offset = pane.screen.next_offset();
        pane.screen
            .append_deferred(
                soyeht_store::segments::Record::Data {
                    offset,
                    bytes: bytes.to_vec(),
                }
                .into(),
            )
            .unwrap();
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
    // A read answers at once with what is held: the tick runs the program.
    assert_eq!(served.read()["state"], "pending");
    assert_eq!(served.runs(), 0);
    let page = served.follow();
    assert_eq!(page["harness"], "registry.opencode");
    assert_eq!(page["state"], "live");
    assert_eq!(page["items"][0]["text"], "hello");
    assert_eq!(served.runs(), 1);
    assert_eq!(
        std::fs::read_to_string(&served.runs).unwrap().trim(),
        format!("api GET /api/session/{CHOSEN}/message?limit=30&order=desc")
    );
    // It ran where the harness of the pane runs.
    assert!(served.work.join("ran-here").is_file());
}

#[test]
fn a_pane_that_writes_nothing_is_listed_only_on_the_slow_interval() {
    let mut served = Served::listing();
    served.follow();
    assert_eq!(served.runs(), 1);
    // Reading, as a client on screen does, costs no process while the pane writes nothing.
    for _ in 0..9 {
        served.rig.advance(served_idle() / 10);
        served.follow();
        assert_eq!(served.runs(), 1);
    }
    served.rig.advance(served_idle() / 10);
    served.follow();
    assert_eq!(served.runs(), 2);
}

#[test]
fn output_of_the_pane_brings_the_next_listing_back_to_the_poll_cadence() {
    let mut served = Served::listing();
    served.follow();
    served.writes(b"thinking");
    // A look is a process: the next one is not before twice the poll interval of a file.
    served.rig.advance(interval());
    served.follow();
    assert_eq!(served.runs(), 1);
    served.rig.advance(interval());
    served.follow();
    assert_eq!(served.runs(), 2);
    // Nothing more was written since.
    served.rig.advance(RENDERED_VIEW_IDLE_POLL_MS as i64);
    served.follow();
    assert_eq!(served.runs(), 2);
}

#[test]
fn a_served_conversation_nobody_reads_any_more_is_not_listed() {
    let mut served = Served::listing();
    served.follow();
    served.rig.advance((RENDERED_VIEW_WATCH_SEC as i64) * 1000);
    // The process runs and writes, and no client has read for the watch time.
    for _ in 0..3 {
        served.writes(b"more");
        advance(&mut served.rig.core).unwrap();
        served.rig.advance(served_idle());
    }
    assert_eq!(served.runs(), 1);
}

#[test]
fn a_server_that_cannot_answer_now_leaves_the_view_as_it_was() {
    let mut never = Served::new("echo 'HTTP 503 Service Unavailable' >&2; exit 1");
    assert_eq!(never.follow()["state"], "pending");
    assert_eq!(never.runs(), 1);

    let mut served = Served::listing();
    served.follow();
    crate::test_paths::write_program(
        &served.program,
        "#!/bin/sh\necho 'HTTP 429 Too Many Requests' >&2; exit 1\n",
    );
    served.rig.advance(served_idle());
    let page = served.follow();
    assert_eq!(page["state"], "live");
    assert_eq!(page["items"][0]["text"], "hello");
}

#[test]
fn a_served_conversation_is_not_listed_once_the_panes_process_is_gone() {
    let mut served = Served::listing();
    served.follow();
    served.process_ends();
    served.writes(b"bye");
    served.rig.advance(served_idle());
    // What was read stays, and neither a read nor the tick runs the program again.
    assert_eq!(served.rig.live_items(), 1);
    served.follow();
    assert_eq!(served.runs(), 1);
    // Once the engine lets the view go there is nothing to read it again from.
    served.rig.advance((RENDERED_VIEW_WATCH_SEC as i64) * 1000);
    advance(&mut served.rig.core).unwrap();
    let page = served.follow();
    assert_eq!(page["state"], "pending");
    assert_eq!(page["items"], json!([]));
    assert_eq!(served.runs(), 1);
}

#[test]
fn an_engine_with_no_supervisor_does_not_know_the_process_runs_and_lists_nothing() {
    let mut served = Served::listing();
    served.rig.core.ptyd = None;
    assert_eq!(served.follow()["state"], "pending");
    assert_eq!(served.runs(), 0);
}

#[test]
fn a_program_that_keeps_failing_is_unreadable_and_run_less_and_less_often() {
    // As an older program that has no such command.
    let mut served = Served::new("echo 'unknown command' >&2; exit 1");
    assert_eq!(served.follow()["state"], "unreadable");
    let idle = RENDERED_VIEW_IDLE_POLL_MS as i64;
    // The wait after a failure is twice the idle interval, then twice that, whatever the pane
    // writes meanwhile.
    for (wait, runs) in [(idle, 1), (idle, 2), (idle * 3, 2), (idle, 3)] {
        served.writes(b"x");
        served.rig.advance(wait);
        assert_eq!(served.follow()["state"], "unreadable");
        assert_eq!(served.runs(), runs, "after {wait} ms more");
    }
}

#[test]
fn a_program_that_is_not_there_any_more_makes_the_view_unreadable_not_pending() {
    let mut served = Served::listing();
    std::fs::remove_file(&served.program).unwrap();
    assert_eq!(served.follow()["state"], "unreadable");
}

#[test]
fn a_served_view_that_comes_back_after_the_watch_time_is_pending_until_its_first_step() {
    let mut served = Served::listing();
    assert_eq!(served.follow()["state"], "live");
    served.rig.advance((RENDERED_VIEW_WATCH_SEC as i64) * 1000);
    advance(&mut served.rig.core).unwrap();
    // The content was let go and is not read at once: the first read says pending, not live.
    let back = served.read();
    assert_eq!(back["state"], "pending");
    assert_eq!(back["items"], json!([]));
    // After the tick steps it again, it is live with its items.
    let live = served.follow();
    assert_eq!(live["state"], "live");
    assert_eq!(live["items"][0]["text"], "hello");
}
