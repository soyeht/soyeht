use super::*;

#[test]
fn what_an_adapter_said_is_bounded_and_has_no_control_characters_when_it_reaches_the_person() {
    let said = soyeht_acp::RpcError {
        code: -32603,
        message: "Internal error".into(),
        data: Some(serde_json::json!({
            "details": format!("\u{1b}[31mread /Users/someone/x\u{0}{}", "y".repeat(10_000))
        })),
    };
    let cause = adapter_cause(&said);
    assert!(
        cause.starts_with("Internal error: [31mread /Users/someone/x"),
        "{cause}"
    );
    assert!(!cause.contains(['\u{1b}', '\u{0}']));
    assert!(cause.len() <= soyeht_protocol::limits::MODEL_REFUSAL_REASON_BYTES);
    assert_eq!(kind(&adapter_failure(&said)), ErrorKind::HarnessUnavailable);
}

#[test]
fn a_startup_failure_names_its_cause_and_a_bare_error_stays_as_it_is() {
    let unknown = soyeht_protocol::Error::UnknownProfile("bogus".into());
    assert_eq!(
        startup_failure(&Error::Protocol(unknown)),
        format!(
            r#"Protocol operation failed: the profile "bogus" is not known (known: {})"#,
            soyeht_protocol::profile::PROFILES
                .map(|profile| profile.name)
                .join(", ")
        )
    );
    assert_eq!(
        startup_failure(&Error::InvalidArguments),
        "Expected --profile, --data-dir or --listen"
    );
}

#[test]
fn a_missing_git_is_its_own_kind_from_every_path_that_runs_it() {
    let wire_error = wire(Error::Vcs(soyeht_vcs::Error::GitUnavailable));
    assert_eq!(wire_error.data.kind, ErrorKind::GitUnavailable);
    assert_eq!(wire_error.message, soyeht_process::GIT_UNAVAILABLE_MESSAGE);
    let wire_error = wire(worktree_process(soyeht_process::Error::GitUnavailable));
    assert_eq!(wire_error.data.kind, ErrorKind::GitUnavailable);
    let wire_error = wire(worktree_process(soyeht_process::Error::TimedOut {
        program: "git".into(),
        after: std::time::Duration::from_secs(1),
    }));
    assert_eq!(wire_error.data.kind, ErrorKind::InternalError);
}

#[test]
fn every_public_kind_is_assigned_at_the_single_wire_boundary() {
    let error = wire(Error::Supervisor(soyeht_ptyd::Error::Remote {
        kind: "stale_engine_generation".into(),
        message: "stale".into(),
    }));
    assert_eq!(error.data.kind, ErrorKind::StaleEngineGeneration);

    let error = wire(Error::Storage(soyeht_store::Error::IdempotencyConflict));
    assert_eq!(error.data.kind, ErrorKind::IdempotencyConflict);

    let error = wire(Error::Acp(soyeht_acp::Error::MissingSessionId));
    assert_eq!(error.data.kind, ErrorKind::HarnessUnavailable);

    assert_eq!(
        wire(stale_attempt("stale")).data.kind,
        ErrorKind::StaleAttempt
    );
    assert_eq!(
        wire(dependency_cycle("cycle")).data.kind,
        ErrorKind::DependencyCycle
    );
    assert_eq!(
        wire(dependency_open("open")).data.kind,
        ErrorKind::DependencyOpen
    );
    let limited = wire(rate_limited("wait", 17));
    assert_eq!(limited.data.kind, ErrorKind::RateLimited);
    assert_eq!(limited.data.retry_after_sec, Some(17));
    assert_eq!(
        wire(Error::Storage(soyeht_store::Error::TaskReservationConflict))
            .data
            .kind,
        ErrorKind::TaskHasOwner
    );
}

#[test]
fn agent_poll_scope_uses_the_failing_boundary_instead_of_a_public_kind_allow_list() {
    assert!(!agent_poll_failure_is_global(&not_found("one pane")));
    assert!(!agent_poll_failure_is_global(&internal("one pane")));
    assert!(agent_poll_failure_is_global(&ptyd_unavailable(
        "shared supervisor"
    )));
    assert!(agent_poll_failure_is_global(&Error::Storage(
        soyeht_store::Error::IdempotencyConflict
    )));
    assert!(agent_poll_failure_is_global(&Error::Io(io::Error::from(
        io::ErrorKind::StorageFull
    ))));
}

#[test]
fn what_the_supervisor_refuses_one_agent_does_not_keep_the_others_waiting() {
    use soyeht_protocol::PaneState;
    use soyeht_ptyd::wire::{Request, Response};
    use std::sync::{Arc, Mutex};

    let (mut core, directory) = crate::test_panes::core_with_workspace("workspace");
    for pane in ["agent-a", "agent-b"] {
        crate::test_panes::insert_agent_pane(&mut core, &directory, pane, "workspace");
        let saved = &mut core.panes.get_mut(pane).unwrap().stored;
        saved.instance_id = Some(pane.into());
        saved.supervisor_id = Some("answering".into());
    }
    // The refusal there is now, if any, and the agents that were asked about.
    let refusal = Arc::new(Mutex::new(Some("too_many_open_files")));
    let asked = Arc::new(Mutex::new(std::collections::BTreeSet::new()));
    let (now, log) = (Arc::clone(&refusal), Arc::clone(&asked));
    core.link_supervisor(Box::new(crate::test_panes::Answering(
        move |request| match request {
            Request::Drain {
                instance_id,
                from_seq,
            } => {
                log.lock().unwrap().insert(instance_id.clone());
                match *now.lock().unwrap() {
                    Some(kind) if instance_id == "agent-a" => Err(soyeht_ptyd::Error::Remote {
                        kind: kind.into(),
                        message: "refused".into(),
                    }),
                    _ => Ok(crate::test_panes::quiet_read(from_seq)),
                }
            }
            _ => Ok(Response::Ok),
        },
    )));
    let mut round = |kind: Option<&'static str>| {
        *refusal.lock().unwrap() = kind;
        asked.lock().unwrap().clear();
        let ended = core.drain_panes().is_ok();
        assert_ne!(
            core.pane("agent-a").unwrap().stored.pane.state,
            PaneState::Dead
        );
        (ended, asked.lock().unwrap().len())
    };
    // The round fails, so it is logged and tried again, but only after both were served.
    assert_eq!(round(Some("too_many_open_files")), (false, 2));
    // A newer engine has the supervisor: nothing more is asked.
    assert_eq!(round(Some("stale_engine_generation")), (false, 1));
    // (The quiet agent rests, so how many are asked is not the point here.)
    assert!(round(None).0);
    crate::test_paths::remove_after(core, directory);
}

#[test]
fn a_failure_logs_its_kind_and_an_io_error_its_io_kind_never_its_text() {
    use soyeht_platform::log::Failure as _;
    let missing = Error::Io(io::Error::new(io::ErrorKind::NotFound, "/private/path"));
    assert_eq!(missing.failure_kind(), "io:NotFound");
    assert_eq!(not_found("a pane").failure_kind(), "not_found");
    assert_eq!(internal("/private/path").failure_kind(), "internal_error");
}
