//! Who is answered when a program asks whether its reports are read (ADR 0211), with a supervisor
//! that guards an input as the real one does: it writes only while the named process is in front.

use super::{answer::NOT_ANSWERED, *};
use crate::{
    hooks::Hooks,
    offload::Background,
    supervisor_link::tests::call_ended,
    terminal_foreground::tests::stuck_disk::{Disk, apply_until, installed},
    test_panes::{Answering, Featured},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use soyeht_ptyd::{
    wire::{FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT, Request, Response},
    wire_kind,
};
use std::sync::{
    Mutex,
    atomic::{AtomicI64, Ordering},
};

const BY_BELL: &[u8] = b"\x1b]7501;?\x07";
const BY_STRING_END: &[u8] = b"\x1b]7501;?\x1b\\";

/// Whether the engine of the test answers, on whatever system the test runs.
struct Answers(bool);

impl Hooks for Answers {
    fn answers_status_questions(&self) -> bool {
        self.0
    }
}

fn claude(pid: u32) -> Vec<Program> {
    vec![program(pid, "/nowhere/bin/claude", &["claude"])]
}

/// What was written, each with the process it was for.
type Written = Arc<Mutex<Vec<(u32, Vec<u8>)>>>;

struct Asking {
    scene: Scene,
    written: Written,
    /// How many receipts the engine let go.
    confirmed: Arc<AtomicI64>,
}

impl Asking {
    /// A terminal that runs `programs`, on a supervisor that lists `features` and that does
    /// `after_read` between the answer to a read of the foreground and the next request.
    fn on(
        programs: Vec<Program>,
        features: &[&str],
        mut after_read: impl FnMut(&Programs) + Send + 'static,
    ) -> Self {
        let mut scene = Scene::running(programs);
        scene.rig.core.hooks = Arc::new(Answers(true));
        let (written, confirmed) = (Written::default(), Arc::new(AtomicI64::new(0)));
        let (log, receipts) = (Arc::clone(&written), Arc::clone(&confirmed));
        let front = scene.rig.programs.clone();
        let mut inner = front.answering();
        let port = Answering(move |request| match request {
            Request::Foreground { .. } => {
                let answer = inner.request(request);
                after_read(&front);
                answer
            }
            Request::GuardedInput {
                instance_id,
                bytes,
                expected_pid,
                ..
            } => {
                if !front.runs(&instance_id, expected_pid) {
                    return Err(soyeht_ptyd::Error::Remote {
                        kind: wire_kind::FOREGROUND_CHANGED.into(),
                        message: String::new(),
                    });
                }
                let bytes = STANDARD.decode(bytes).unwrap();
                let count = bytes.len();
                log.lock().unwrap().push((expected_pid, bytes));
                Ok(Response::Accepted { bytes: count })
            }
            Request::ConfirmInput { .. } => {
                receipts.fetch_add(1, Ordering::SeqCst);
                Ok(Response::Ok)
            }
            Request::Input { .. } => panic!("the answer is never a plain input"),
            request => inner.request(request),
        });
        let features = features.iter().map(|name| (*name).to_owned()).collect();
        let core = &mut scene.rig.core;
        core.link_supervisor(Box::new(Featured(Box::new(port), features)));
        Self {
            scene,
            written,
            confirmed,
        }
    }

    fn running(programs: Vec<Program>) -> Self {
        Self::on(
            programs,
            &[FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT],
            |_| {},
        )
    }

    fn written(&self) -> Vec<(u32, Vec<u8>)> {
        self.written.lock().unwrap().clone()
    }

    fn asked(&self) -> usize {
        self.scene.rig.programs.asked()
    }

    /// A question that no earlier one holds back.
    fn ask_later(&mut self) {
        self.scene.rig.advance(PACE_MS);
        self.scene.print(BY_BELL);
    }

    fn finish(self) {
        self.scene.rig.finish();
    }
}

#[test]
fn the_harness_that_needs_it_is_answered_once_as_it_asked_and_its_reports_are_shown() {
    for question in [BY_BELL, BY_STRING_END] {
        let mut asking = Asking::running(claude(40));
        // Cut between two reads, and followed by what the harness asks next.
        asking.scene.print(&question[..question.len() - 1]);
        assert_eq!(asking.asked(), 0);
        asking.scene.print(&question[question.len() - 1..]);
        assert_eq!(asking.written(), [(40, question.to_vec())]);
        assert_eq!(asking.confirmed.load(Ordering::SeqCst), 1);
        // The read named the harness, so its first report is shown as it comes.
        asking.scene.report("state=working:app=claude-code");
        assert_eq!(asking.scene.state(), PaneState::Working);

        // The same process asks again: it is read, and gets nothing more.
        asking.ask_later();
        assert_eq!((asking.asked(), asking.written().len()), (2, 1));
        // The next run of the harness is another process.
        asking.scene.runs(claude(41));
        asking.ask_later();
        assert_eq!(asking.written()[1..], [(41, BY_BELL.to_vec())]);
        asking.finish();
    }
}

#[test]
fn a_question_any_other_program_prints_is_not_answered() {
    let opencode = vec![program(9, "/nowhere/bin/opencode", &["opencode"])];
    let ssh = vec![program(9, "/usr/bin/ssh", &["ssh", "host"])];
    for programs in [shell(), ssh, codex(9), opencode, vec![]] {
        let mut asking = Asking::running(programs);
        asking.scene.print(BY_BELL);
        assert_eq!((asking.asked(), asking.written().len()), (1, 0));
        asking.finish();
    }
}

#[test]
fn an_answer_that_would_come_too_late_is_not_written_then_or_later() {
    let clock = Arc::new(crate::supervisor_link::tests::Manual(AtomicI64::new(5_000)));
    let slow = Arc::clone(&clock);
    // The supervisor takes a second to say what runs.
    let features = [FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT];
    let mut asking = Asking::on(claude(40), &features, move |_| {
        slow.0.fetch_add(1_000, Ordering::SeqCst);
    });
    asking.scene.rig.core.clock = clock.clone();
    asking.scene.print(BY_BELL);
    assert_eq!((asking.asked(), asking.written().len()), (1, 0));
    // The one try of this process is over.
    let tracker = &asking.scene.rig.core.terminal_status().trackers[&asking.scene.pane];
    assert!(tracker.questions.was_tried(40));
    asking.finish();
}

#[test]
fn a_harness_that_lost_the_terminal_after_the_read_leaves_nothing_at_the_prompt() {
    let instance = "shell-instance";
    let features = [FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT];
    let mut asking = Asking::on(claude(40), &features, move |front| {
        front.set(instance, shell());
    });
    asking.scene.print(BY_BELL);
    assert_eq!((asking.asked(), asking.written().len()), (1, 0));
    // The refusal is of the process, not of the link.
    assert!(asking.scene.rig.core.supervisor().is_ok());
    asking.scene.runs(claude(40));
    asking.ask_later();
    assert_eq!(asking.written(), []);
    asking.finish();
}

#[test]
fn questions_without_end_cost_one_read_of_the_foreground_a_second() {
    let mut asking = Asking::running(shell());
    for _ in 0..100 {
        asking.scene.print(&BY_BELL.repeat(50));
        advance(&mut asking.scene.rig.core).unwrap();
        asking.scene.rig.advance(30);
    }
    // Three seconds: the first at once, then one a second.
    assert_eq!(asking.asked(), 3);

    // One that waits for its turn wakes the tick for it, and is answered if it is still in time.
    asking.scene.runs(claude(40));
    let wait = asking.scene.wakes_in();
    assert!(wait.is_some_and(|wait| wait <= Duration::from_secs(1)));
    asking.scene.rig.advance(100);
    advance(&mut asking.scene.rig.core).unwrap();
    assert_eq!((asking.asked(), asking.written().len()), (4, 1));
    assert_eq!(asking.scene.wakes_in(), None);
    asking.finish();
}

#[test]
fn nothing_is_written_on_windows_or_through_a_supervisor_that_cannot_guard_it() {
    // The shipped engine asks the platform.
    let shipped = crate::hooks::NoHooks.answers_status_questions();
    assert_eq!(shipped, !cfg!(windows));
    let all = [FEATURE_FOREGROUND, FEATURE_GUARDED_INPUT];
    for (features, answers) in [
        (&all[..], false),
        (&all[..1], true),
        (&all[1..], true),
        (&[], true),
    ] {
        let mut asking = Asking::on(claude(40), features, |_| {});
        asking.scene.rig.core.hooks = Arc::new(Answers(answers));
        asking.scene.print(BY_BELL);
        assert_eq!((asking.asked(), asking.written().len()), (0, 0));
        // It is no failure: nothing waits for the tick, and nothing is logged.
        assert_eq!(asking.scene.wakes_in(), None);
        assert!(!call_ended(&asking.scene.rig.core, NOT_ANSWERED));
        asking.finish();
    }
}

#[test]
fn a_question_that_waited_is_not_answered_through_a_new_link_that_cannot_guard_it() {
    let mut asking = Asking::running(shell());
    asking.scene.print(BY_BELL);
    asking.scene.runs(claude(40));
    asking.scene.print(BY_BELL);
    assert!(asking.scene.wakes_in().is_some());
    // The link alone is replaced: nothing found the pane again on it.
    let foreground_only = vec![FEATURE_FOREGROUND.to_owned()];
    let link = Featured(asking.scene.rig.programs.answering(), foreground_only);
    asking.scene.rig.core.link_supervisor(Box::new(link));
    asking.scene.rig.advance(PACE_MS);
    advance(&mut asking.scene.rig.core).unwrap();
    // The one read is the one for the shell.
    assert_eq!((asking.asked(), asking.written().len()), (1, 0));
    assert_eq!(asking.scene.wakes_in(), None);
    assert!(!call_ended(&asking.scene.rig.core, NOT_ANSWERED));
    asking.finish();
}

#[test]
fn a_try_that_ends_after_its_process_left_the_pane_changes_nothing_of_the_next_one() {
    let after_the_try = |change: fn(&mut Scene)| {
        let mut asking = Asking::running(claude(40));
        let job = format!("terminal.status-answer:{}", asking.scene.pane);
        // The jobs run on workers, so the end of the try waits until the test applies it.
        asking.scene.rig.core.background = Background::default();
        asking.scene.print(BY_BELL);
        apply_until(&mut asking.scene.rig.core, |core| {
            core.background.is_active(&job)
        });
        change(&mut asking.scene);
        apply_until(&mut asking.scene.rig.core, |core| {
            !core.background.is_active(&job)
        });
        assert_eq!(asking.written().len(), 1);
        asking
    };

    let closed = after_the_try(|scene| {
        let pane = scene.rig.core.panes.get_mut(&scene.pane).unwrap();
        pane.stored.closed = true;
        scene.rig.core.terminal_status_mut().forget(&scene.pane);
    });
    assert!(closed.scene.rig.core.terminal_status().trackers.is_empty());
    closed.finish();

    let replaced = after_the_try(|scene| {
        let pane = scene.rig.core.panes.get_mut(&scene.pane).unwrap();
        pane.stored.instance_id = Some("next".into());
        let service = scene.rig.core.terminal_status_mut();
        service.adopted(&scene.pane, "next");
        report_working(&mut scene.rig.core, &scene.pane);
    });
    let tracker = &replaced.scene.rig.core.terminal_status().trackers[&replaced.scene.pane];
    assert_eq!(
        (tracker.instance_id.as_str(), tracker.live.iter().count()),
        ("next", 1)
    );
    assert!(!tracker.questions.was_tried(40));
    assert_eq!(replaced.scene.state(), PaneState::Working);
    replaced.finish();
}

#[test]
fn a_question_the_engine_catches_up_on_is_not_answered_and_a_lost_link_forgets_no_answer() {
    let mut asking = Asking::running(claude(40));
    let scene = &mut asking.scene;
    scene.rig.programs.print(&scene.instance, BY_BELL);
    scene.find_again();
    scene.rig.core.drain_terminal(&scene.pane).unwrap();
    assert_eq!((asking.asked(), asking.written().len()), (0, 0));

    asking.ask_later();
    assert_eq!(asking.written().len(), 1);
    // The link is made again, not the engine: the process is still the one that was answered.
    asking.scene.find_again();
    asking.scene.print(b"text");
    asking.ask_later();
    assert_eq!((asking.asked(), asking.written().len()), (2, 1));
    asking.finish();
}

#[test]
fn the_answer_is_written_and_its_place_in_the_line_given_up_before_the_manifest_is_read() {
    let folder = crate::test_paths::scratch_folder("npm-asking");
    let programs = installed(&folder, "@anthropic-ai/claude-code", "2.1.354", 40);
    let mut asking = Asking::running(programs);
    let disk = Disk::stuck_in(&mut asking.scene.rig.core);
    let (pane, instance) = (asking.scene.pane.clone(), asking.scene.instance.clone());
    // The first read of the output may be the pane's own job, so it is applied until the try runs.
    asking.scene.print(BY_BELL);
    let job = format!("terminal.status-answer:{pane}");
    apply_until(&mut asking.scene.rig.core, |core| {
        let tracker = &core.terminal_status().trackers[&pane];
        tracker.questions.was_tried(40) || disk.begun() > 0
    });
    disk.wait_for_a_read();
    assert_eq!(asking.written(), [(40, BY_BELL.to_vec())]);
    // What the person types next waits for nobody but the receipt of the answer, which is let go
    // while the disk is still stuck.
    let turn = asking.scene.rig.core.turn(&[&instance]);
    turn.wait();
    assert!(turn.is_next(), "the pane's input waits for the disk");
    drop(turn);
    apply_until(&mut asking.scene.rig.core, |core| {
        !core.background.is_active(&job)
    });
    disk.assert_still_stuck();

    disk.let_go();
    apply_until(&mut asking.scene.rig.core, |core| {
        let harness = &core.panes[&pane].stored.pane.terminal_harness;
        harness
            .as_ref()
            .is_some_and(|harness| harness.version.is_some())
    });
    asking.finish();
}

#[test]
fn a_backward_clock_jump_does_not_freeze_status_question_answers() {
    let mut asking = Asking::running(shell());
    asking.scene.print(BY_BELL);
    assert_eq!(asking.asked(), 1);
    asking.scene.runs(claude(40));
    asking.scene.rig.advance(-60_000);
    asking.scene.print(BY_BELL);
    assert_eq!(asking.written(), [(40, BY_BELL.to_vec())]);
    asking.finish();
}

#[test]
fn a_try_that_writes_nothing_still_waits_for_the_send_ahead_of_it() {
    let mut asking = Asking::running(shell());
    let (pane, instance) = (asking.scene.pane.clone(), asking.scene.instance.clone());
    let job = format!("terminal.status-answer:{pane}");
    asking.scene.rig.core.background = Background::default();
    let ahead = asking.scene.rig.core.turn(&[&instance]);
    asking.scene.print(BY_BELL);
    apply_until(&mut asking.scene.rig.core, |core| {
        core.background.is_active(&job)
    });
    let behind = asking.scene.rig.core.turn(&[&instance]);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while asking.asked() == 0 {
        assert!(std::time::Instant::now() < deadline, "never scanned");
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(50));
    asking.scene.rig.core.apply_background();
    assert!(!behind.is_next(), "a send behind passed the one ahead");
    assert!(asking.scene.rig.core.background.is_active(&job));

    drop(ahead);
    apply_until(&mut asking.scene.rig.core, |core| {
        !core.background.is_active(&job)
    });
    assert!(behind.is_next());
    asking.finish();
}
