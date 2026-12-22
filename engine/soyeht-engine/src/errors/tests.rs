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
fn a_failure_logs_its_kind_and_an_io_error_its_io_kind_never_its_text() {
    use soyeht_platform::log::Failure as _;
    let missing = Error::Io(io::Error::new(io::ErrorKind::NotFound, "/private/path"));
    assert_eq!(missing.failure_kind(), "io:NotFound");
    assert_eq!(not_found("a pane").failure_kind(), "not_found");
    assert_eq!(internal("/private/path").failure_kind(), "internal_error");
}
