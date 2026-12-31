use super::*;
use crate::agents::{pending::UserOperation, state::HarnessSwitchCheckpoint};
use crate::ports::StorePort;
use crate::{
    agents::state::State,
    model::{RunningPane, StoredPane},
    screen::Screen,
};
use soyeht_protocol::{AvatarBinding, HarnessLaunch, Pane, PaneMode, PaneState};
use std::fs;

/// The record of a switch of the test agent to "other", with the queue paused or not before it.
pub(crate) fn checkpoint(previous_queue_paused: bool) -> HarnessSwitchCheckpoint {
    HarnessSwitchCheckpoint {
        user: UserOperation {
            scope: "scope".into(),
            key: "key".into(),
        },
        from_harness: "test".into(),
        to_harness: "other".into(),
        to_name: "Other".into(),
        candidate_instance_key: "candidate-key".into(),
        previous_queue_paused,
        model: None,
        effort: None,
    }
}

/// Records a switch of the test agent to "other" that must be ready by `deadline`.
pub(super) fn arm_switch(core: &mut Core, deadline: Instant) {
    let mut state = core.agents.agent("agent").state.clone();
    state.harness_switch = Some(checkpoint(false));
    core.agents.get_mut("agent").unwrap().state = state;
    core.agents.set_switch(
        "agent".into(),
        HarnessSwitchRuntime {
            params: PaneHarnessSwitchParams {
                pane_id: "agent".into(),
                harness: "other".into(),
                model: None,
                effort: None,
                acknowledged_package: None,
                idempotency_key: "key".into(),
            },
            launch: HarnessLaunch {
                id: "other".into(),
                name: "Other".into(),
                command: "/other".into(),
                args: Vec::new(),
                version: "1".into(),
                environment: None,
            },
            binary_digest: "digest".into(),
            candidate: None,
            deadline,
            stages: Stages::start(Instant::now()),
        },
    );
}

/// The request that started the switch is waiting for its result.
pub(super) fn await_switch_result(core: &mut Core) {
    StorePort::mutate(&mut core.store, "scope", "key", "switch", |_| {
        Ok((json!({"_nativePending": "candidate-key"}), Vec::new()))
    })
    .unwrap();
}

/// Arms a pending switch on `"agent"` with a spawned candidate process `candidate_id`.
pub(crate) fn arm_switch_with_candidate(core: &mut Core, candidate_id: &str) {
    arm_switch(core, Instant::now() + SWITCH_TIMEOUT);
    let saved = core.panes["agent"].stored.clone();
    let state = core.agents.agent("agent").state.clone();
    let mut candidate = candidate_with(saved, state, CandidatePhase::Initializing);
    candidate.instance.instance_id = candidate_id.into();
    core.agents.switch_mut("agent").unwrap().candidate = Some(candidate);
}

/// A candidate process of `saved`, running the session `state` in `phase`.
pub(super) fn candidate_with(saved: StoredPane, state: State, phase: CandidatePhase) -> Candidate {
    Candidate {
        instance: Instance {
            instance_id: "candidate".into(),
            supervisor_id: "answering".into(),
            spawn: Spawn {
                instance_key: "candidate-key".into(),
                generation: 2,
                kind: ProcessKind::PipesAcp,
                cwd: String::new(),
                argv: Vec::new(),
                env: Default::default(),
                cols: 80,
                rows: 24,
            },
            pid: 7,
            closed: false,
            exit_code: None,
        },
        saved,
        state,
        decoder: Decoder::new(0),
        raw_output: Vec::new(),
        consumed: 0,
        phase,
        default_mode: None,
        sign_in_refused: false,
        outgoing: None,
    }
}

#[test]
fn a_switch_step_waits_for_the_supervisor_off_the_lock() {
    use crate::test_panes::{Answering, apply_until_done, core_with_agent, quiet_read};
    let (mut core, _directory) = core_with_agent(&[]);
    core.background = crate::offload::Background::default();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = std::sync::Arc::clone(&asked);
    // The supervisor answers the spawn only once the test lets it. A step that waited for it
    // under the lock would never see the release, which no load on the host can imitate.
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let released = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let was_released = std::sync::Arc::clone(&released);
    core.link_supervisor(Box::new(Answering(move |request| {
        Ok(match request {
            Request::Spawn(spawn) => {
                record.lock().unwrap().push("spawn");
                was_released.store(
                    gate.recv_timeout(Duration::from_secs(30)).is_ok(),
                    std::sync::atomic::Ordering::SeqCst,
                );
                Response::Instance(Instance {
                    instance_id: "candidate".into(),
                    supervisor_id: "answering".into(),
                    spawn,
                    pid: 7,
                    closed: false,
                    exit_code: None,
                })
            }
            Request::Input { bytes, .. } => {
                record.lock().unwrap().push("initialize");
                Response::Accepted {
                    bytes: STANDARD.decode(bytes).unwrap().len(),
                }
            }
            Request::Drain { from_seq, .. } => quiet_read(from_seq),
            _ => Response::Ok,
        })
    })));
    arm_switch(&mut core, Instant::now() + SWITCH_TIMEOUT);

    core.advance_harness_switches().unwrap();
    // A step on its way is not started again.
    core.advance_harness_switches().unwrap();
    // Both ticks returned while the supervisor was still holding the spawn.
    assert!(core.agents.switch("agent").unwrap().candidate.is_none());
    assert!(core.background.is_active("switch:agent"));

    release.send(()).unwrap();
    apply_until_done(&mut core, "switch:agent");
    assert!(
        released.load(std::sync::atomic::Ordering::SeqCst),
        "the switch waited for the supervisor"
    );
    let candidate = core
        .agents
        .switch("agent")
        .unwrap()
        .candidate
        .as_ref()
        .unwrap();
    assert_eq!(candidate.instance.instance_id, "candidate");
    assert_eq!(*asked.lock().unwrap(), ["spawn", "initialize"]);
}

/// The events the store holds under `name`.
pub(super) fn events_named(core: &mut Core, name: &str) -> Vec<soyeht_store::database::Event> {
    core.store
        .replay(0)
        .unwrap()
        .1
        .into_iter()
        .filter(|event| event.method == name)
        .collect()
}

/// A switch past its deadline with a candidate that is still starting, advanced once; the queue
/// was `paused_before` when the switch began.
fn expire_a_switch(core: &mut Core, paused_before: bool) {
    // What the candidate said is read once more before it is given up for being late.
    core.link_supervisor(Box::new(crate::test_panes::Answering(|request| {
        Ok(match request {
            Request::Drain { from_seq, .. } => crate::test_panes::quiet_read(from_seq),
            _ => Response::Ok,
        })
    })));
    let past = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .expect("the clock has run for a second");
    arm_switch(core, past);
    let agent = core.agents.get_mut("agent").unwrap();
    agent.state.queue_paused = true;
    if let Some(checkpoint) = agent.state.harness_switch.as_mut() {
        checkpoint.previous_queue_paused = paused_before;
    }
    await_switch_result(core);
    let candidate = candidate_with(
        core.panes["agent"].stored.clone(),
        core.agents.agent("agent").state.clone(),
        CandidatePhase::Initializing,
    );
    core.agents.switch_mut("agent").unwrap().candidate = Some(candidate);
    core.advance_harness_switches().unwrap();
}

/// Its listeners are a harness's own, so the list of local servers leaves them out.
#[test]
fn the_candidate_of_a_switch_is_one_of_the_agents_programs() {
    let (mut core, _directory) = crate::test_panes::core_with_agent(&[]);
    arm_switch(&mut core, Instant::now() + SWITCH_TIMEOUT);
    assert!(core.agent_program_pids().is_empty());
    let candidate = candidate_with(
        core.panes["agent"].stored.clone(),
        core.agents.agent("agent").state.clone(),
        CandidatePhase::Opening,
    );
    core.agents.switch_mut("agent").unwrap().candidate = Some(candidate);
    assert_eq!(core.agent_program_pids(), [7].into());
}

#[test]
fn a_queue_paused_before_a_switch_stays_paused_when_the_switch_fails() {
    let (mut core, _directory) = crate::test_panes::core_with_agent(&[]);
    core.agents
        .get_mut("agent")
        .unwrap()
        .state
        .enqueue(
            "held".into(),
            soyeht_protocol::PromptOrigin::Human,
            "now".into(),
        )
        .unwrap();
    expire_a_switch(&mut core, true);

    assert!(core.agents.agent("agent").state.queue_paused);
    assert!(
        events_named(&mut core, event::PANE_QUEUE_RESUMED).is_empty(),
        "the switch did not pause this queue, so it does not give it back"
    );
}

#[test]
fn a_switch_past_its_deadline_restores_the_pane_and_retires_the_candidate() {
    let (mut core, _directory) = crate::test_panes::core_with_agent(&[]);
    expire_a_switch(&mut core, false);

    assert!(!core.agents.has_switches());
    let state = &core.agents.agent("agent").state;
    assert!(state.harness_switch.is_none());
    let retired = &state.retired_processes;
    assert_eq!(retired.len(), 1);
    assert_eq!(retired[0].instance_id, "candidate");
    let pane = &core.panes["agent"].stored.pane;
    assert_eq!(pane.state, PaneState::Idle);
    assert_eq!(pane.phrase, "Original agent session restored");
    assert!(!state.queue_paused);
    let failed = events_named(&mut core, event::PANE_HARNESS_SWITCH_FAILED);
    assert_eq!(failed.len(), 1);
    let resumed = events_named(&mut core, event::PANE_QUEUE_RESUMED);
    assert_eq!(resumed.len(), 1, "the queue the switch held is given back");
    assert_eq!(resumed[0].params["paused"], false);
    assert_eq!(failed[0].params["restored"], true);
    assert_eq!(failed[0].params["toHarness"], "other");
    assert!(
        failed[0].params["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("did not become ready in time"))
    );
}

#[test]
fn closed_agent_does_not_abort_switch_recovery_or_retired_cleanup() {
    let root = std::env::temp_dir().join(format!("soyeht-closed-agent-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    let mut core = Core::open(&root).unwrap();
    let pane_id = "closed-agent".to_owned();
    let state = State::new(
        HarnessLaunch {
            id: "test".into(),
            name: "Test".into(),
            command: "/test".into(),
            args: Vec::new(),
            version: "1".into(),
            environment: None,
        },
        "digest".into(),
        None,
    )
    .unwrap();
    let pane = Pane {
        name: "Closed agent".into(),
        state: PaneState::Dead,
        phrase: "Agent pane closed".into(),
        record: true,
        ..crate::test_panes::pane(
            &pane_id,
            "workspace",
            PaneMode::Agent,
            &root.display().to_string(),
        )
    };
    let screen = Screen::open(&root.join("sessions").join(&pane_id), true).unwrap();
    core.panes.insert(
        pane_id.clone(),
        RunningPane {
            stored: StoredPane {
                pane,
                closed: true,
                instance_key: "closed-instance".into(),
                instance_id: None,
                supervisor_id: None,
                sequence_base: 0,
            },
            screen,
        },
    );
    core.agents.track(pane_id, state);

    core.recover_harness_switches(&[]).unwrap();
    core.cleanup_retired_agent_processes().unwrap();
    crate::test_paths::remove_after(core, root);
}

/// A candidate session of `harness` in `current`, opened under the ceiling a Claude agent in
/// `chief_mode` puts on the pane.
fn candidate_under_ceiling(harness: &str, current: &str, chief_mode: &str) -> Candidate {
    use crate::test_panes::{CLAUDE_MODES, CODEX_MODES, agent_with_modes};
    let chief = agent_with_modes("claude", chief_mode, &CLAUDE_MODES);
    let mut state = agent_with_modes(harness, current, &CODEX_MODES);
    state.session_id = Some("candidate-session".into());
    state.mode_ceiling = Some(crate::agents::mode_ceiling::ModeCeiling::of(&chief, false));
    state.mode_ceiling.as_mut().unwrap().reopened();
    candidate_with(
        crate::model::StoredPane {
            pane: crate::test_panes::pane("agent", "workspace", PaneMode::Agent, "/"),
            closed: false,
            instance_key: "candidate-key".into(),
            instance_id: None,
            supervisor_id: None,
            sequence_base: 0,
        },
        state,
        CandidatePhase::Opening,
    )
}

#[test]
fn a_candidate_above_the_ceiling_is_moved_down_before_the_continuation_prompt() {
    let (mut core, _directory) = crate::test_panes::core_with_agent(&[]);
    // Codex opens in `agent`, which ranks with the chief's `auto`: not within the ceiling.
    let mut candidate = candidate_under_ceiling("codex", "agent", "auto");
    let sent = core
        .begin_continuation_or_commit("agent", "Codex", &mut candidate)
        .unwrap();
    assert!(!sent || candidate.outgoing.is_none());
    let Some(Message::Request { method, params, .. }) = &candidate.outgoing else {
        panic!("the candidate was not asked for a lower mode");
    };
    assert_ne!(method, "session/prompt", "no turn ran before the check");
    assert!(params.to_string().contains("read-only"), "{params}");
    assert!(matches!(
        candidate.phase,
        CandidatePhase::Configuring { .. }
    ));
}

#[test]
fn a_candidate_within_the_ceiling_goes_on_and_one_with_no_mode_within_it_ends_the_switch() {
    let (mut core, _directory) = crate::test_panes::core_with_agent(&[]);
    let mut within = candidate_under_ceiling("codex", "read-only", "auto");
    assert!(core.hold_candidate_ceiling(&mut within).unwrap());
    assert!(within.outgoing.is_none());
    // Codex has no plan mode and nothing below it: a plan ceiling leaves it no mode.
    let mut none = candidate_under_ceiling("codex", "agent", "plan");
    let error = core
        .begin_continuation_or_commit("agent", "Codex", &mut none)
        .unwrap_err();
    assert_eq!(
        errors::kind(&error),
        soyeht_protocol::ErrorKind::HarnessUnavailable
    );
    assert!(none.outgoing.is_none(), "nothing was sent to the harness");
}

#[test]
fn a_candidate_that_stays_above_the_ceiling_after_the_correction_ends_the_switch() {
    let (mut core, _directory) = crate::test_panes::core_with_agent(&[]);
    let mut candidate = candidate_under_ceiling("codex", "agent", "auto");
    assert!(!core.hold_candidate_ceiling(&mut candidate).unwrap());
    // The harness confirmed but still runs `agent`: the correction is not tried twice.
    assert!(core.hold_candidate_ceiling(&mut candidate).is_err());
}

#[test]
fn the_candidate_of_an_avatar_pane_is_the_avatars_and_is_owed_its_persona() {
    let (mut core, _directory) = crate::test_panes::core_with_agent(&[]);
    arm_switch(&mut core, Instant::now() + Duration::from_secs(30));
    core.agents.get_mut("agent").unwrap().state.avatar = true;
    let launch = core.agents.switch("agent").unwrap().launch.clone();
    let (draft, _) = core
        .draft_switch_candidate("agent", &launch, "digest")
        .unwrap();
    assert!(draft.state.avatar);

    // A candidate whose adapter has no system prompt is owed the persona by its next prompt, ahead
    // of the queue it takes over; one that takes the system prompt is owed nothing.
    let original = core.agent_state("agent").unwrap();
    let mut candidate = candidate_under_ceiling("codex", "agent", "auto");
    candidate.state.avatar = true;
    core.carry_queue(&mut candidate, &original, None).unwrap();
    assert!(candidate.state.persona_pending);
    let mut taking = candidate_under_ceiling("codex", "agent", "auto");
    taking.state.avatar = true;
    taking.state.initialized = Some(crate::test_panes::initialization(true));
    core.carry_queue(&mut taking, &original, None).unwrap();
    assert!(!taking.state.persona_pending);
    // A pane that is not an avatar's is owed nothing.
    let mut ordinary = candidate_under_ceiling("codex", "agent", "auto");
    core.carry_queue(&mut ordinary, &original, None).unwrap();
    assert!(!ordinary.state.persona_pending);
}

/// The binding of the workspace of the test agent, with the harness, model and effort given.
fn seed_binding(core: &mut Core, harness: &str, model: Option<&str>, effort: Option<&str>) {
    use soyeht_store::avatars as library;
    let avatar = crate::test_panes::avatar("avatar", "Sabio");
    let binding = soyeht_protocol::AvatarBinding {
        workspace_id: "workspace".into(),
        avatar_id: "avatar".into(),
        harness: harness.into(),
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
        hearing: None,
        voice: None,
        persona: String::new(),
        revision: "1".into(),
    };
    crate::ports::StorePort::mutate(&mut core.store, "test", "seed-avatar", "seed", |tx| {
        library::insert_in(tx, &avatar)?;
        library::bind_in(tx, &binding)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
}

/// A switch of the avatar pane to "other" with the model and effort given, committed by the engine.
fn commit_avatar_switch(core: &mut Core) {
    arm_switch(core, Instant::now() + Duration::from_secs(30));
    let agent = core.agents.get_mut("agent").unwrap();
    agent.state.avatar = true;
    let checkpoint = agent.state.harness_switch.as_mut().unwrap();
    checkpoint.model = Some("m2".into());
    checkpoint.effort = Some("high".into());
    core.agents.take_switch("agent");
    await_switch_result(core);
    let mut candidate = candidate_under_ceiling("codex", "agent", "auto");
    candidate.state.avatar = true;
    core.commit_switch_candidate("agent", "Other", &mut candidate, None)
        .unwrap();
}

fn avatar_changes(core: &mut Core) -> usize {
    core.store
        .replay(0)
        .unwrap()
        .1
        .iter()
        .filter(|event| event.method == "avatar.changed")
        .count()
}

/// The binding after the commit of a switch of the avatar pane that the binding `(harness, model)`
/// started from, and how many `avatar.changed` the commit published.
fn after_the_commit(
    harness: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> (AvatarBinding, usize) {
    let (mut core, _directory) = crate::test_panes::core_with_agent(&[]);
    seed_binding(&mut core, harness, model, effort);
    commit_avatar_switch(&mut core);
    let binding = soyeht_store::avatars::binding(&core.store, "workspace")
        .unwrap()
        .unwrap();
    (binding, avatar_changes(&mut core))
}

#[test]
fn the_end_of_a_switch_of_an_avatar_pane_records_the_harness_model_and_effort_it_asked_for() {
    let (binding, changes) = after_the_commit("test", Some("m1"), None);
    assert_eq!(binding.harness, "other");
    assert_eq!(binding.model.as_deref(), Some("m2"));
    assert_eq!(binding.effort.as_deref(), Some("high"));
    assert_eq!(binding.revision, "2");
    assert_eq!(changes, 1);
}

#[test]
fn a_switch_the_assignment_recorded_already_is_not_recorded_again() {
    let (binding, changes) = after_the_commit("other", Some("m2"), Some("high"));
    assert_eq!(binding.revision, "1");
    assert_eq!(changes, 0);
}

/// The restore gives back a queue with nothing to hold, but not the one a switch holds.
#[test]
fn a_restart_leaves_the_queue_of_a_switch_that_was_running_to_the_switch() {
    let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
    let mut state = core.agents.agent("agent").state.clone();
    state.queue_paused = true;
    state.harness_switch = Some(checkpoint(false));
    let saved = core.panes["agent"].stored.clone();
    let changes = crate::agents::Changes::default();
    core.commit_agent(saved, state, changes, None, serde_json::json!({}))
        .unwrap();
    drop(core);

    let core = Core::open(&directory).unwrap();

    assert!(core.agents.agent("agent").state.queue_paused);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_switch_never_leaves_an_empty_queue_paused() {
    let (core, _directory) = crate::test_panes::core_with_agent(&[]);
    let held_before = checkpoint(true);
    let mut state = core.agents.agent("agent").state.clone();
    state.queue_paused = true;

    let events = queue_released("agent", &held_before, &mut state);
    assert!(!state.queue_paused);
    assert_eq!(events.len(), 1, "nothing waits, so nothing is held");
    assert_eq!(events[0].0, event::PANE_QUEUE_RESUMED);

    state.queue_paused = true;
    state
        .enqueue_identified(
            "continuation:one".into(),
            "package".into(),
            soyeht_protocol::PromptOrigin::Automatic,
            "now".into(),
        )
        .unwrap();
    let events = queue_released("agent", &held_before, &mut state);
    assert!(!state.queue_paused, "the engine's package is no message");
    assert_eq!(events.len(), 1);

    state.queue_paused = true;
    state
        .enqueue(
            "held".into(),
            soyeht_protocol::PromptOrigin::Human,
            "now".into(),
        )
        .unwrap();
    let events = queue_released("agent", &held_before, &mut state);
    assert!(state.queue_paused, "the interruption still holds a message");
    assert!(events.is_empty());
}

fn fail_switch_in_phase(
    core: &mut Core,
    phase: Phase,
    phrase: &str,
) -> (Pane, State, Value, String) {
    arm_switch(core, Instant::now() + SWITCH_TIMEOUT);
    await_switch_result(core);
    let agent = core.agents.get_mut("agent").unwrap();
    agent.state.queue_paused = true;
    agent.state.phase = phase;
    let stored = &mut core.panes.get_mut("agent").unwrap().stored;
    stored.pane.phrase = phrase.into();
    core.restore_failed_switch("agent", "The selected harness exited during startup", None)
        .unwrap();
    let pane = core.panes["agent"].stored.pane.clone();
    let state = core.agents.agent("agent").state.clone();
    let event = events_named(core, event::PANE_HARNESS_SWITCH_FAILED)
        .pop()
        .unwrap()
        .params;
    let last_text = core
        .store
        .agent_transcript("agent", None, 10)
        .unwrap()
        .items
        .pop()
        .unwrap()
        .text;
    (pane, state, event, last_text)
}

#[test]
fn a_failed_switch_keeps_a_faulted_or_starting_pane_in_its_own_state() {
    let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
    core.agents
        .get_mut("agent")
        .unwrap()
        .state
        .enqueue("waiting".into(), PromptOrigin::Human, "now".into())
        .unwrap();
    let (pane, state, event, text) =
        fail_switch_in_phase(&mut core, Phase::Faulted, "Agent process exited");
    assert_eq!(pane.state, PaneState::Dead);
    assert_eq!(pane.phrase, "Agent process exited");
    assert_eq!(state.phase, Phase::Faulted);
    assert!(!state.queue_paused);
    assert_eq!(state.queue.len(), 1);
    assert_eq!(event["restored"], false);
    assert_eq!(
        text,
        "The switch to Other failed. The original agent session has stopped."
    );
    crate::test_paths::remove_after(core, directory);

    for (phase, expected_phrase, expected_sentence) in [
        (
            Phase::NeedsLogin,
            "Sign in from a terminal, then send a message",
            "The original agent session requires sign-in.",
        ),
        (
            Phase::Opening,
            "Starting agent session",
            "The original agent session is still starting.",
        ),
    ] {
        let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
        let (pane, _, event, text) = fail_switch_in_phase(&mut core, phase, "Switching to Other");
        assert_eq!(pane.state, PaneState::Starting);
        assert_eq!(pane.phrase, expected_phrase);
        assert_eq!(event["restored"], false);
        assert_eq!(
            text,
            format!("The switch to Other failed. {expected_sentence}")
        );
        crate::test_paths::remove_after(core, directory);
    }

    let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
    core.agents.get_mut("agent").unwrap().state.initialized = Some(
        soyeht_acp::session::Initialization::parse(&json!({
            "protocolVersion": 1,
            "authMethods": [{"id": "login", "name": "Login"}]
        }))
        .unwrap(),
    );
    let (pane, _, _, _) = fail_switch_in_phase(&mut core, Phase::NeedsLogin, "Switching to Other");
    assert_eq!(pane.phrase, "Sign-in required");
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_switch_waits_for_a_sign_in_terminal_and_the_old_agent_does_not_restart_under_it() {
    let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
    let params = PaneHarnessSwitchParams {
        pane_id: "agent".into(),
        harness: "other".into(),
        model: None,
        effort: None,
        acknowledged_package: None,
        idempotency_key: "key".into(),
    };
    for phase in [Phase::Initializing, Phase::ProbeNew, Phase::Ready] {
        core.agents.get_mut("agent").unwrap().state.phase = phase;
        assert!(core.switchable(&params).is_ok());
    }
    core.agents.get_mut("agent").unwrap().state.login_pane_id = Some("login".into());
    let error = core.switchable(&params).unwrap_err();
    assert_eq!(errors::kind(&error), soyeht_protocol::ErrorKind::PaneBusy);

    core.agents.get_mut("agent").unwrap().state.login_pane_id = None;
    arm_switch(&mut core, Instant::now() + SWITCH_TIMEOUT);
    await_switch_result(&mut core);
    core.agents.get_mut("agent").unwrap().state.phase = Phase::RestartAfterProbe;
    let generation = core.panes["agent"].stored.pane.generation;
    core.advance_pass("agent").unwrap();
    core.panes.get_mut("agent").unwrap().stored.pane.state = PaneState::Dead;
    core.poll_agent("agent").unwrap();
    assert_eq!(core.panes["agent"].stored.pane.generation, generation);
    assert_eq!(
        core.agents.agent("agent").state.phase,
        Phase::RestartAfterProbe
    );
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn switching_to_a_harness_with_client_modes_applies_mode_and_holds_ceiling() {
    use crate::test_panes::{CLAUDE_MODES, agent_with_modes};
    let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
    arm_switch(&mut core, Instant::now() + SWITCH_TIMEOUT);
    await_switch_result(&mut core);
    let chief = agent_with_modes("first", "auto", &CLAUDE_MODES);
    let mut state = crate::test_panes::ready_agent_state();
    state.launch.id = "other".into();
    state.session_id = Some("candidate-session".into());
    state.mode = Some("allow_all".into());
    state.mode_ceiling = Some(crate::agents::mode_ceiling::ModeCeiling::of(&chief, false));
    crate::agents::configuration::open_session(&mut state, Options::default()).unwrap();
    let mut candidate = candidate_with(
        core.panes["agent"].stored.clone(),
        state,
        CandidatePhase::Opening,
    );
    let committed = core
        .configure_or_continue(
            "agent",
            "Other",
            &mut candidate,
            vec![("mode".into(), "allow_all".into())],
        )
        .unwrap();
    assert!(committed);
    let committed_state = &core.agents.agent("agent").state;
    assert_eq!(committed_state.options.current_mode(), Some("ask"));
    assert_eq!(committed_state.mode.as_deref(), Some("ask"));
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn switching_harnesses_drops_permission_rules_and_rollback_keeps_them() {
    let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
    core.agents
        .get_mut("agent")
        .unwrap()
        .state
        .permission_rules
        .insert("shell:rm".into(), true);
    arm_switch(&mut core, Instant::now() + SWITCH_TIMEOUT);
    await_switch_result(&mut core);
    let launch = core.agents.switch("agent").unwrap().launch.clone();
    let (draft, _) = core
        .draft_switch_candidate("agent", &launch, "digest")
        .unwrap();
    assert!(draft.state.permission_rules.is_empty());
    core.restore_failed_switch("agent", "failed", None).unwrap();
    assert_eq!(
        core.agents
            .agent("agent")
            .state
            .permission_rules
            .get("shell:rm"),
        Some(&true)
    );
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn switching_replaces_waiting_packages_on_commit_and_keeps_move_prompts() {
    let (mut core, directory) = crate::test_panes::core_with_agent(&[]);
    let agent = &mut core.agents.get_mut("agent").unwrap().state;
    let pkgs = [
        "continuation:old",
        "continuation:move:1",
        "continuation:move:continue:2",
    ];
    for id in pkgs {
        agent
            .enqueue_identified(id.into(), id.into(), PromptOrigin::Automatic, "now".into())
            .unwrap();
    }
    let queued = agent
        .enqueue("queued".into(), PromptOrigin::Human, "now".into())
        .unwrap();
    let original = core.agent_state("agent").unwrap();
    fn ids(s: &State) -> Vec<&str> {
        s.queue.iter().map(|p| p.prompt_id.as_str()).collect()
    }
    let saved = core.panes["agent"].stored.clone();
    let mut committed = candidate_with(saved.clone(), original.clone(), CandidatePhase::Opening);
    let carried = std::slice::from_ref(&queued.prompt_id);
    core.carry_queue(&mut committed, &original, Some(carried))
        .unwrap();
    assert_eq!(ids(&committed.state), &pkgs[1..]);
    assert_eq!(committed.state.carried.len(), 1);
    assert_eq!(committed.state.carried[0].prompt_id, queued.prompt_id);
    let mut empty_pkg = candidate_with(saved, original.clone(), CandidatePhase::Opening);
    core.carry_queue(&mut empty_pkg, &original, None).unwrap();
    assert_eq!(ids(&empty_pkg.state), ids(&original));
    arm_switch(&mut core, Instant::now() + SWITCH_TIMEOUT);
    await_switch_result(&mut core);
    core.restore_failed_switch("agent", "failed", None).unwrap();
    assert_eq!(ids(&core.agents.agent("agent").state), ids(&original));
    crate::test_paths::remove_after(core, directory);
}
