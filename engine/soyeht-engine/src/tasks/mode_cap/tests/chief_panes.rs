//! The mode of a pane a chief opens with no task (contract 23), ranked as a task's executor is
//! where a running agent announces the modes, and held to the ceiling when the session opens where
//! none does.

use super::*;

fn executor(harness: &str, mode: Option<&str>) -> TaskExecutor {
    TaskExecutor {
        workspace_default: false,
        harness: Some(harness.into()),
        model: None,
        effort: None,
        permission_mode: mode.map(Into::into),
    }
}

fn opened(rig: &Rig, harness: &str, mode: Option<&str>) -> Result<Option<ModeCeiling>> {
    let mut preset = executor(harness, mode);
    let chief = Rig::actor(Role::Chief, Some("chief"));
    rig.core.cap_opened_pane_mode(&chief, &mut preset)
}

fn is_refused(result: Result<Option<ModeCeiling>>) -> bool {
    result.is_err_and(|error| errors::kind(&error) == ErrorKind::ForbiddenRole)
}

#[test]
fn a_harness_no_agent_runs_keeps_the_ceiling_to_rank_its_modes_when_the_session_opens() {
    let rig = Rig::new("claude", "plan");
    let ceiling = Some(ModeCeiling::of_opened_pane(&agent("claude", "plan")));
    // A task cannot be dispatched there: no running agent announces what a mode ranks.
    assert!(!rig.allows("stub", "plan"));
    // A chief's pane can, with or without a mode: the session ranks what the harness runs.
    assert_eq!(opened(&rig, "stub", Some("plan")).unwrap(), ceiling);
    assert_eq!(opened(&rig, "stub", None).unwrap(), ceiling);
}

#[test]
fn a_harness_a_running_agent_announces_is_ranked_before_the_pane_exists() {
    // (the chief's mode, the codex mode named, whether the pane may open): a mode at or below the
    // chief's rank opens, equal rank counting on another harness; full access never does.
    let cases = [
        ("auto", Some("read-only"), true),
        ("auto", Some("agent"), true),
        ("auto", None, true),
        ("auto", Some("agent-full-access"), false),
        ("default", Some("read-only"), true),
        ("default", Some("workspace-write"), true),
        ("default", Some("agent"), false),
        ("default", None, true),
        ("plan", Some("read-only"), false),
        ("plan", None, false),
        ("bypassPermissions", Some("agent"), true),
        ("bypassPermissions", Some("agent-full-access"), false),
    ];
    for (chief, named, opens) in cases {
        let rig = Rig::new("claude", chief);
        let result = opened(&rig, "codex", named);
        assert_eq!(
            result.is_ok(),
            opens,
            "a {chief} chief opening codex in {named:?}: {result:?}"
        );
        assert!(opens || is_refused(result));
    }
}

#[test]
fn an_unnamed_mode_is_the_chiefs_own_on_its_harness() {
    let rig = Rig::new("claude", "auto");
    let mut same = TaskExecutor {
        workspace_default: false,
        harness: Some("claude".into()),
        model: None,
        effort: None,
        permission_mode: None,
    };
    let chief = Rig::actor(Role::Chief, Some("chief"));
    rig.core.cap_opened_pane_mode(&chief, &mut same).unwrap();
    assert_eq!(same.permission_mode.as_deref(), Some("auto"));
}

#[test]
fn a_person_is_not_capped_in_the_panes_they_open_through_the_same_check() {
    let rig = Rig::new("claude", "plan");
    let mut preset = executor("codex", Some("agent"));
    let person = Rig::actor(Role::HumanLocal, None);
    assert_eq!(
        rig.core.cap_opened_pane_mode(&person, &mut preset).unwrap(),
        None
    );
}

#[test]
fn a_pane_the_ceiling_stops_leaves_its_harness_set_up() {
    let mut rig = started_executor("codex", "agent", "plan", "plan");
    StorePort::mutate(&mut rig.core.store, "test", "ready", "ready", |change| {
        let ready = soyeht_protocol::HarnessSetupState::Ready;
        soyeht_store::agents::save_harness_readiness(change, "codex", ready, None, 1)?;
        Ok((json!({}), Vec::new()))
    })
    .unwrap();
    rig.core.configure_initial_agent("executor").unwrap();
    // The ceiling stopped the pane, not the harness: `harness.list` still says it is set up.
    let setup = rig.core.store.harness_readiness("codex").unwrap().unwrap();
    assert_eq!(setup.state, soyeht_protocol::HarnessSetupState::Ready);
}

#[test]
fn the_refusal_of_a_named_mode_lists_the_modes_to_give() {
    let rig = Rig::new("claude", "default");
    let named = opened(&rig, "codex", Some("agent"))
        .unwrap_err()
        .to_string();
    assert!(
        named.contains("Modes you may give: read-only, workspace-write"),
        "{named}"
    );
    assert!(!named.contains("Name one you may give"), "{named}");
    // A chief with no mode within reach is told to ask the person.
    let plan = Rig::new("claude", "plan");
    let none = opened(&plan, "codex", None).unwrap_err().to_string();
    assert!(none.contains("tell the person"), "{none}");
}

#[test]
fn the_refusal_of_a_default_the_chief_did_not_name_says_to_name_a_mode() {
    let mut rig = Rig::new("claude", "default");
    StorePort::mutate(
        &mut rig.core.store,
        "test",
        "default-mode",
        "seed",
        |change| {
            let key = soyeht_protocol::setting::harness_default_mode_key("codex");
            change.set_setting(&key, &json!("agent"))?;
            Ok((json!({}), Vec::new()))
        },
    )
    .unwrap();
    let message = opened(&rig, "codex", None).unwrap_err().to_string();
    assert!(
        message.contains("Name one you may give in permissionMode: read-only, workspace-write"),
        "{message}"
    );
}

#[test]
fn a_chief_whose_own_mode_has_no_announced_kind_matches_no_rank_on_another_harness() {
    // A permission profile of the person's announces no kind, so the chief has no rank to match:
    // the lowest rank of another harness, which an equal rank would let through, is refused.
    let rig = Rig::new("codex", "permission-profile:work");
    assert!(is_refused(opened(&rig, "claude", Some("plan"))));
    // The same chief on a mode with a rank matches it.
    let ranked = Rig::new("claude", "plan");
    assert!(opened(&ranked, "codex", Some("read-only")).is_err());
    let standard = Rig::new("claude", "default");
    assert!(opened(&standard, "codex", Some("read-only")).is_ok());
}
