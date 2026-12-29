//! The reports on their way from the output of a terminal to the state of its pane, with a
//! supervisor that says what each terminal prints and runs.

use super::*;
use crate::terminal_foreground::tests::{Programs, Rig, program};
use soyeht_ptyd::wire::{Instance, Program};
use std::time::Duration;

mod answers;

const SCAN_MS: i64 = 2_000;

fn codex(pid: u32) -> Vec<Program> {
    vec![program(pid, "/nowhere/bin/codex", &["codex"])]
}

fn shell() -> Vec<Program> {
    vec![program(7, "/bin/zsh", &["-zsh"])]
}

/// Makes the harness of `pane` one that has reported that it works, for a test elsewhere.
pub(crate) fn report_working(core: &mut Core, pane: &str) {
    let instance = core.panes[pane].stored.instance_id.clone().unwrap();
    let front = Front {
        pid: 40,
        reports_as: Some("codex"),
        asks_first: false,
        through_shell: false,
    };
    let read = core.terminal_status_mut().number_read();
    take_front(core, pane, &instance, read, Some(front)).unwrap();
    tell(core, pane, &["state=working:app=codex"]);
}

/// One read of the output of `pane` told `bodies`.
pub(crate) fn tell(core: &mut Core, pane: &str, bodies: &[&str]) {
    let instance = core.panes[pane].stored.instance_id.clone().unwrap();
    let mut news = News::default();
    for body in bodies {
        news.tell(scan::report(body.as_bytes()).unwrap());
    }
    let service = core.terminal_status_mut();
    let found = Found {
        made: service.tracker(pane, &instance).made,
        scanner: scan::Scanner::default(),
        catch_up: CatchUp::None,
        news,
        question: None,
    };
    take_reports(core, pane, &instance, found).unwrap();
}

/// A terminal pane, which no app watches unless a test says so.
struct Scene {
    rig: Rig,
    pane: String,
    instance: String,
}

impl Scene {
    fn running(programs: Vec<Program>) -> Self {
        let mut rig = Rig::new();
        let (pane, instance) = rig.terminal("shell");
        rig.programs.set(&instance, programs);
        Self {
            rig,
            pane,
            instance,
        }
    }

    /// A pane whose harness, the process `pid`, has reported `state` and was read in front.
    fn reporting(pid: u32, state: &str) -> Self {
        let mut scene = Self::running(codex(pid));
        scene.report(&format!("state={state}:app=codex"));
        scene.read();
        scene
    }

    fn print(&mut self, bytes: &[u8]) {
        self.rig.programs.print(&self.instance, bytes);
        self.rig.core.drain_terminal(&self.pane).unwrap();
    }

    fn report(&mut self, body: &str) {
        self.print(format!("\x1b]7501;{body}\x1b\\").as_bytes());
    }

    fn runs(&self, programs: Vec<Program>) {
        self.rig.programs.set(&self.instance, programs);
    }

    /// The tick, once the next coalesced read of the foreground may start.
    fn read(&mut self) {
        self.rig.advance(SCAN_MS);
        self.rig.core.advance_foreground().unwrap();
        advance(&mut self.rig.core).unwrap();
    }

    fn shown(&self) -> Shown {
        let pane = &self.rig.core.panes[&self.pane].stored.pane;
        let known = [
            "Working",
            "Waits at its prompt",
            "Asks for permission",
            "Waits for you",
            "Shell exited",
            SHELL_ACTIVE,
        ];
        Shown {
            state: pane.state.clone(),
            source: pane.source.clone(),
            confidence: pane.confidence,
            phrase: known.into_iter().find(|p| *p == pane.phrase).unwrap(),
        }
    }

    fn state(&self) -> PaneState {
        self.shown().state
    }

    /// How long the tick may sleep for what this module waits on.
    fn wakes_in(&self) -> Option<Duration> {
        let mut next = Next::default();
        due(&self.rig.core, &mut next, self.rig.core.now_ms());
        next.soonest()
    }

    fn assert_unknown(&self) {
        assert_eq!(self.shown(), Shown::nothing());
    }

    /// The engine finds the process again, as after a restart.
    fn find_again(&mut self) {
        let process = Instance {
            instance_id: self.instance.clone(),
            supervisor_id: "answering".into(),
            spawn: crate::test_panes::pty_spawn("key"),
            pid: 7,
            closed: false,
            exit_code: None,
        };
        self.rig.core.adopt(&self.pane, &process).unwrap();
        self.rig.core.terminal_status_mut().found_again(&self.pane);
    }
}

#[test]
fn a_report_waits_for_the_read_that_names_its_harness_and_is_shown_with_no_app_watching() {
    let mut scene = Scene::running(codex(40));
    scene.report("state=working:app=codex");
    scene.assert_unknown();
    // The report makes the read due, for this pane alone.
    let mut next = Next::default();
    let core = &scene.rig.core;
    core.foreground_due(&mut next, core.now_ms());
    assert!(next.soonest().is_some());

    scene.read();
    let shown = scene.shown();
    assert_eq!(shown.state, PaneState::Working);
    assert_eq!(shown.source, StateSource::Osc);
    assert!(scene.rig.harness_of(&scene.pane).is_some());
    assert_eq!(scene.rig.programs.asked(), 1);

    // The process is known now: the next one is shown as it is read.
    scene.rig.advance(PACE_MS);
    scene.report("state=blocked:app=codex:kind=permission");
    assert_eq!(scene.state(), PaneState::WaitingForYou);
    assert_eq!(scene.rig.programs.asked(), 1);
    scene.rig.finish();
}

#[test]
fn the_read_of_the_panes_that_report_does_not_stand_for_a_read_of_every_terminal() {
    let mut scene = Scene::running(codex(40));
    let (other, _) = scene.rig.terminal("other");
    scene.rig.core.foreground_mut().note_output(&other);
    scene.report("state=working:app=codex");
    scene.read();
    assert_eq!(scene.rig.programs.asked(), 1);
    // No app watches, so the other pane was not read: a list of the harnesses asks.
    let sender = scene.rig.agent_binding("chief");
    scene.rig.agent_list(&sender);
    assert_eq!(scene.rig.programs.asked(), 2);
    scene.rig.finish();
}

#[test]
fn a_report_with_no_known_harness_in_front_or_from_another_program_says_nothing() {
    let host = |name: &str| vec![program(9, &format!("/usr/bin/{name}"), &[name, "host"])];
    let claude = vec![program(9, "/nowhere/bin/claude", &["claude"])];
    let agy = vec![program(9, "/nowhere/bin/agy", &["agy"])];
    for programs in [
        shell(),
        host("ssh"),
        host("tmux"),
        host("cat"),
        claude,
        agy,
        vec![],
    ] {
        let mut scene = Scene::running(programs);
        scene.report("state=blocked:app=codex:kind=permission");
        scene.read();
        scene.assert_unknown();
        let status = scene.rig.core.terminal_status();
        assert!(
            !status.needs_read(&scene.pane),
            "it waits for no other read"
        );
        scene.rig.finish();
    }
    // A program that is no known harness, and a root that names none, are not even asked about.
    for body in ["state=working:app=flood", "state=working"] {
        let mut scene = Scene::running(codex(40));
        scene.report(body);
        scene.read();
        assert_eq!(scene.rig.programs.asked(), 0, "{body}");
        scene.rig.finish();
    }
}

#[test]
fn a_part_with_no_program_takes_the_one_of_the_root_that_is_held() {
    let mut scene = Scene::reporting(40, "idle");
    scene.rig.advance(PACE_MS);
    scene.report("state=blocked:id=startup/hooks:kind=permission");
    assert_eq!(scene.state(), PaneState::WaitingForYou);
    scene.rig.advance(PACE_MS);
    scene.report("state=clear:id=startup");
    assert_eq!(scene.state(), PaneState::Idle);
    scene.rig.advance(PACE_MS);
    scene.report("state=clear");
    scene.assert_unknown();
    scene.rig.finish();
}

#[test]
fn a_report_ends_when_its_process_leaves_the_foreground_without_a_word() {
    let mut scene = Scene::reporting(40, "working");
    assert_eq!(scene.state(), PaneState::Working);
    // Killed, or suspended: the shell has the terminal again and prints its prompt.
    scene.runs(shell());
    scene.print(b"$ ");
    scene.read();
    scene.assert_unknown();
    assert_eq!(scene.rig.harness_of(&scene.pane), None);
    // Brought back with `fg`: the same process, unknown until it reports again.
    scene.runs(codex(40));
    scene.rig.watch();
    scene.print(b"\x1b[2J");
    scene.read();
    scene.assert_unknown();
    scene.report("state=idle:app=codex");
    assert_eq!(scene.state(), PaneState::Idle);
    // A quiet pane is not read again, however long the harness waits.
    let asked = scene.rig.programs.asked();
    scene.read();
    scene.read();
    assert_eq!(scene.rig.programs.asked(), asked + 1);
    assert_eq!(scene.state(), PaneState::Idle);
    scene.rig.finish();
}

#[test]
fn another_run_of_the_same_harness_keeps_what_it_told_and_nothing_of_the_one_before() {
    let mut scene = Scene::reporting(40, "idle");
    scene.report("state=blocked:id=startup/hooks:app=codex");
    scene.read();
    assert_eq!(scene.state(), PaneState::WaitingForYou);
    // Killed and started again between two reads. The new run has said that it is idle.
    scene.runs(codex(41));
    scene.report("state=idle:app=codex");
    scene.read();
    assert_eq!(scene.state(), PaneState::Idle);
    scene.rig.finish();
}

#[test]
fn a_read_that_started_before_a_report_or_before_a_later_read_does_not_end_it() {
    let mut scene = Scene::running(shell());
    let early = scene.rig.core.terminal_status_mut().number_read();
    let late = scene.rig.core.terminal_status_mut().number_read();
    scene.report("state=working:app=codex");
    let front = |pid| {
        Some(Front {
            pid,
            reports_as: Some("codex"),
            asks_first: false,
            through_shell: false,
        })
    };
    let (pane, instance) = (scene.pane.clone(), scene.instance.clone());
    let core = &mut scene.rig.core;
    // The shell was still in front when these reads were asked.
    assert!(take_front(core, &pane, &instance, late, None).unwrap());
    let now = core.terminal_status_mut().number_read();
    assert!(take_front(core, &pane, &instance, now, front(40)).unwrap());
    // The answer of a read asked before it comes last.
    assert!(!take_front(core, &pane, &instance, early, None).unwrap());
    assert_eq!(scene.state(), PaneState::Working);
    scene.rig.finish();
}

#[test]
fn a_program_that_reports_without_end_costs_one_change_a_second_and_the_newest_wins() {
    let mut scene = Scene::reporting(40, "idle");
    scene.rig.advance(PACE_MS);
    scene.report("state=working:app=codex");
    assert_eq!(
        scene.state(),
        PaneState::Working,
        "the first is told at once"
    );
    scene.rig.advance(1);
    let written = scene.rig.core.store.change_counter();
    let flood: String = (0..5_000)
        .map(|n| {
            let state = if n % 2 == 0 {
                "working"
            } else {
                "blocked:kind=permission"
            };
            format!("\x1b]7501;state={state}:app=codex:id=n{n}\x07")
        })
        .collect();
    for part in flood.as_bytes().chunks(20_000) {
        scene.print(part);
        advance(&mut scene.rig.core).unwrap();
    }
    assert_eq!(scene.rig.core.store.change_counter(), written);
    assert_eq!(scene.state(), PaneState::Working);
    let wait = u64::try_from(PACE_MS - 1).unwrap();
    assert_eq!(scene.wakes_in(), Some(Duration::from_millis(wait)));
    let tracker = &scene.rig.core.terminal_status().trackers[&scene.pane];
    assert_eq!(
        tracker.live.iter().count(),
        soyeht_protocol::limits::STATUS_REPORTS
    );

    scene.rig.advance(PACE_MS);
    advance(&mut scene.rig.core).unwrap();
    assert_eq!(scene.state(), PaneState::WaitingForYou);
    // Nothing is owed any more: the tick may sleep.
    assert_eq!(scene.wakes_in(), None);
    scene.rig.finish();
}

#[test]
fn a_report_in_output_the_engine_catches_up_on_is_not_taken() {
    let mut scene = Scene::reporting(40, "working");
    // The engine goes and comes back. The harness reached a dialog meanwhile.
    scene.rig.programs.print(
        &scene.instance,
        b"\x1b]7501;state=blocked:app=codex:kind=permission\x07\x1b]7501;state=don",
    );
    scene.find_again();
    scene.assert_unknown();
    scene.rig.core.drain_terminal(&scene.pane).unwrap();
    scene.read();
    scene.assert_unknown();
    // What ends after the first read is news, also when it began before.
    scene.print(b"e:app=codex\x07");
    scene.read();
    assert_eq!(scene.state(), PaneState::Idle);
    scene.rig.finish();
}

#[test]
fn a_read_that_was_on_its_way_when_the_process_was_found_again_does_not_end_the_catching_up() {
    let mut scene = Scene::running(codex(40));
    let (pane, instance) = (scene.pane.clone(), scene.instance.clone());
    let core = &mut scene.rig.core;
    let clock = Arc::clone(&core.clock);
    let search = core.terminal_status_mut().search(&pane, &instance, clock);
    let bytes = b"\x1b]7501;state=idle:app=codex\x07";
    let output = Output {
        from_seq: 0,
        next_seq: bytes.len() as u64,
        end_seq: bytes.len() as u64,
        bytes: String::new(),
        gap: None,
        exited: false,
    };
    let found = search.run(&output, bytes, 0);
    scene.find_again();
    let core = &mut scene.rig.core;
    take_reports(core, &pane, &instance, found).unwrap();
    let tracker = &core.terminal_status().trackers[&pane];
    assert_eq!(tracker.catch_up, CatchUp::Everything);
    assert!(tracker.waiting.is_empty());
    scene.rig.finish();
}

#[test]
fn old_output_that_takes_several_reads_stays_old_until_its_end() {
    let body = b"\x1b]7501;state=idle:app=codex\x07";
    let length = body.len() as u64;
    let read = |search: Search, from_seq: u64| {
        let output = Output {
            from_seq,
            next_seq: from_seq + length,
            // Two sequences were there at the first read, and a third by the second.
            end_seq: if from_seq == 0 {
                2 * length
            } else {
                3 * length
            },
            bytes: String::new(),
            gap: None,
            exited: false,
        };
        search.run(&output, body, from_seq)
    };
    let mut search = Search {
        made: 0,
        clock: Arc::new(crate::ports::SystemClock),
        scanner: scan::Scanner::default(),
        catch_up: CatchUp::Everything,
    };
    let mut news = Vec::new();
    for number in 0..3 {
        let found = read(search, number * length);
        news.push(found.news.len());
        search = Search {
            made: 0,
            clock: Arc::new(crate::ports::SystemClock),
            scanner: found.scanner,
            catch_up: found.catch_up,
        };
    }
    assert_eq!(news, [0, 0, 1]);
    assert_eq!(search.catch_up, CatchUp::None);
}

#[test]
fn output_that_was_lost_ends_the_sequence_it_cut() {
    let mut scanner = scan::Scanner::default();
    scanner.feed(b"\x1b]7501;state=idle:app=co", |_, _| {});
    let search = Search {
        made: 0,
        clock: Arc::new(crate::ports::SystemClock),
        scanner,
        catch_up: CatchUp::None,
    };
    let bytes = b"dex\x07";
    let output = Output {
        from_seq: 100,
        next_seq: 104,
        end_seq: 104,
        bytes: String::new(),
        gap: None,
        exited: false,
    };
    assert_eq!(search.run(&output, bytes, 24).news.len(), 0);
}

#[test]
fn a_terminal_that_ended_shows_nothing_of_its_harness_and_is_owed_nothing() {
    let mut scene = Scene::reporting(40, "working");
    scene.report("state=blocked:app=codex");
    scene
        .rig
        .core
        .terminal_status_mut()
        .trackers
        .get_mut(&scene.pane)
        .unwrap()
        .owed = true;
    let mut dead = scene.rig.core.panes[&scene.pane].stored.clone();
    dead.pane.state = PaneState::Dead;
    dead.pane.phrase = "Shell exited".into();
    scene.rig.core.save_runtime(&scene.pane, dead).unwrap();
    let shown = scene.shown();
    assert_eq!((shown.source, shown.confidence), (StateSource::None, 0.0));
    scene.rig.advance(PACE_MS);
    advance(&mut scene.rig.core).unwrap();
    assert_eq!(scene.state(), PaneState::Dead);
    assert_eq!(scene.wakes_in(), None);
    scene.rig.finish();
}

#[test]
fn an_older_supervisor_that_cannot_say_what_runs_leaves_the_state_unknown_and_the_tick_asleep() {
    let mut scene = Scene::running(codex(40));
    let programs: &Programs = &scene.rig.programs;
    let older = programs.answering();
    scene.rig.core.link_supervisor(older);
    scene.report("state=working:app=codex");
    scene.read();
    scene.assert_unknown();
    assert_eq!(scene.rig.programs.asked(), 0);
    let core = &scene.rig.core;
    let mut next = Next::default();
    core.foreground_due(&mut next, core.now_ms());
    assert!(next.soonest().is_none());
    scene.rig.finish();
}

#[test]
fn a_backward_clock_jump_does_not_freeze_paced_status_updates() {
    let mut scene = Scene::reporting(40, "idle");
    scene.rig.advance(PACE_MS);
    scene.report("state=working:app=codex");
    scene.report("state=blocked:app=codex:kind=permission");
    assert_eq!(scene.state(), PaneState::Working);

    scene.rig.advance(-60_000);
    assert_eq!(scene.wakes_in(), Some(Duration::ZERO));
    advance(&mut scene.rig.core).unwrap();
    assert_eq!(scene.state(), PaneState::WaitingForYou);
    scene.rig.finish();
}

#[test]
fn a_previous_runs_blocked_report_does_not_leak_into_the_next_run() {
    let mut scene = Scene::reporting(40, "idle");
    scene.report("state=blocked:id=startup/hooks:app=codex");
    // Pid 40 exits and pid 41 starts before any foreground scan runs.
    scene.runs(codex(41));
    scene.report("state=idle:app=codex");
    scene.read();
    assert_eq!(scene.state(), PaneState::Idle);
    scene.rig.finish();
}

#[test]
fn another_run_keeps_a_part_it_told_between_two_roots() {
    let mut scene = Scene::reporting(40, "idle");
    scene.read();
    scene.runs(codex(41));
    scene.report("state=idle:app=codex");
    scene.report("state=blocked:id=startup/hooks:app=codex");
    scene.report("state=idle:app=codex");
    scene.report("state=idle:app=opencode");
    scene.read();
    assert_eq!(scene.state(), PaneState::WaitingForYou);
    scene.rig.finish();
}
