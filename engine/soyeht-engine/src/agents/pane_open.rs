//! `agent.pane.open`: the chief of a workspace opens a pane in its own workspace (ADR 0182,
//! contract 23). An agent, a terminal or an editor pane is made by the same code as the person's
//! `pane.create`; the pane is announced by the `pane.created` event that every client already
//! draws, which carries the chief as its actor. A web pane is `web.open`'s.

use super::{
    harness_name,
    preparation::{prepare_harness, prepare_off_lock},
    state::State,
};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    panes::{
        Extras, Prepared,
        create_offload::{FOLDER_LIMIT, requested_directory},
        process_directory,
    },
};
use serde_json::Value;
use soyeht_platform::log;
use soyeht_protocol::{
    Actor, AgentPaneOpenParams, AgentPaneOpenResult, ChiefPaneMode, PaneCreateParams, PaneMode,
    Role, TaskExecutor, method,
};
use std::path::Path;

/// What [`prepare`] reads off the lock before [`open_with`] judges the request again under it.
enum PreparedOpen {
    Agent(harness_name::Lookup, Result<String>),
    Shell(String),
}

/// Opens the pane `raw` asks for in the workspace of the chief bound to `connection`. The folder
/// of its process and the catalogue lookup and program of an agent's harness are read off the lock
/// once everything else allows the pane, and the whole request is judged again with them.
pub(crate) fn open(core: &mut Core, connection: &str, raw: &Value) -> Result<Outcome> {
    open_with(core, connection, raw, None)
}

fn open_with(
    core: &mut Core,
    connection: &str,
    raw: &Value,
    prepared: Option<PreparedOpen>,
) -> Result<Outcome> {
    let mut params: AgentPaneOpenParams = model::typed_params(raw)?;
    let (actor, chief, workspace) = chief_workspace(core, connection)?;
    if params
        .workspace_id
        .as_deref()
        .is_some_and(|requested| requested != workspace)
    {
        return Err(errors::forbidden_role(
            "A chief opens panes only in its own workspace",
        ));
    }
    let mode = params.mode.clone();
    if mode == ChiefPaneMode::Editor {
        if params.path.is_none() {
            return Err(errors::invalid(
                "An editor pane needs a file of the workspace",
            ));
        }
    } else if mode == ChiefPaneMode::Agent && params.harness.is_none() {
        return Err(errors::invalid("An agent pane needs a harness"));
    } else if mode == ChiefPaneMode::Terminal && params.harness.is_some() {
        // A harness in a terminal starts the person's own CLI in the mode its configuration
        // gives, which no ceiling here can bound: a chief opens an agent pane for that.
        return Err(errors::forbidden_role(
            "A chief opens a harness as an agent pane, not in a terminal",
        ));
    }
    let prepared = match prepared {
        Some(PreparedOpen::Agent(lookup, cwd)) => {
            // Any harness of the catalogue, by its id or by the name people give it ("codex",
            // "Claude Code"), once the person has set it up and signed in to it.
            let (harness, prepared) = harness_name::finish(core, lookup)?;
            params.harness = Some(harness);
            Some(Prepared::Agent(prepared, cwd?))
        }
        Some(PreparedOpen::Shell(cwd)) => Some(Prepared::Shell(cwd)),
        // The name is not an id yet: what the pane may do is judged once it is.
        None if mode != ChiefPaneMode::Editor => {
            super::chief_panes::require_room(core, &chief, &workspace)?;
            return prepare(
                core,
                connection,
                raw,
                &create_params(&workspace, &params, None),
            );
        }
        None => None,
    };
    let (create, ceiling) = pane_to_open(core, &actor, &workspace, &params)?;
    let Some(prepared) = prepared else {
        super::chief_panes::admit(core, &chief, &workspace)?;
        let reply = core.editor_pane_create(connection, (method::AGENT_PANE_OPEN, raw), &workspace);
        return reply.map(|reply| log_opened(&mode, Outcome::Reply(reply)));
    };
    if let Prepared::Agent(harness, _) = &prepared {
        core.check_agent_pane(connection, &create, harness)?;
    }
    super::chief_panes::admit(core, &chief, &workspace)?;
    let extras = ceiling.map(|ceiling| Extras {
        setup: Box::new(move |state: &mut State| state.mode_ceiling = Some(ceiling)),
        reply: Box::new(|pane_id| {
            let result = AgentPaneOpenResult {
                pane_id: pane_id.to_owned(),
            };
            Ok((model::to_value(&result)?, Vec::new()))
        }),
        apply: Box::new(|_, _| Ok(())),
    });
    let request = (method::AGENT_PANE_OPEN, raw);
    core.create_process_pane(connection, request, &create, prepared, extras)
        .map(|outcome| log_opened(&mode, outcome))
}

/// Looks at the folder of the pane, and resolves and reads an agent's harness, off the lock.
fn prepare(
    core: &Core,
    connection: &str,
    raw: &Value,
    create: &PaneCreateParams,
) -> Result<Outcome> {
    let folder = requested_directory(core, create)?;
    let then = |core: &mut Core, connection: &str, raw: &Value, prepared| {
        open_with(core, connection, raw, Some(prepared))
    };
    Ok(if let Some(requested) = create.harness.clone() {
        let read = move |directory: &Path| {
            let lookup = harness_name::prepare(directory, &requested)?;
            Ok(PreparedOpen::Agent(lookup, process_directory(&folder)))
        };
        prepare_harness(core, connection, method::AGENT_PANE_OPEN, raw, read, then)
    } else {
        let request = (method::AGENT_PANE_OPEN, raw);
        let look = move |_: &Path| process_directory(&folder).map(PreparedOpen::Shell);
        prepare_off_lock(core, connection, request, FOLDER_LIMIT, look, then)
    })
}

/// Logs that the pane exists, once it does: a request that failed opened nothing.
fn log_opened(mode: &ChiefPaneMode, outcome: Outcome) -> Outcome {
    log::event(
        "engine.chief_pane_opened",
        &[("mode", &errors::wire_name(mode))],
    );
    outcome
}

/// The chief the connection speaks for, its pane and the workspace of that pane.
fn chief_workspace(core: &Core, connection: &str) -> Result<(Actor, String, String)> {
    let actor = core
        .clients
        .get(connection)
        .and_then(|client| client.actor.clone())
        .ok_or_else(|| errors::unauthorized("Handshake required"))?;
    if actor.role != Role::Chief {
        return Err(errors::forbidden_role(
            "Only the chief of a workspace opens panes with agent.pane.open",
        ));
    }
    let pane = actor
        .pane_id
        .clone()
        .ok_or_else(|| errors::unauthorized("Agent binding has no pane identity"))?;
    let workspace = core
        .panes
        .get(&pane)
        .filter(|running| !running.stored.closed && running.stored.pane.mode == PaneMode::Agent)
        .map(|running| running.stored.pane.workspace_id.clone())
        .ok_or_else(|| errors::unauthorized("Bound agent pane is unavailable"))?;
    Ok((actor, pane, workspace))
}

/// The `pane.create` the request stands for, and the ceiling an agent pane keeps: it opens in
/// no mode above its chief's own, which is what a task's executor gets (contract 03) and never
/// a mode that approves everything, which only a person gives. A harness no agent runs has its
/// modes ranked when the pane's session opens (`Core::cap_opened_pane_mode`).
fn pane_to_open(
    core: &Core,
    actor: &Actor,
    workspace: &str,
    params: &AgentPaneOpenParams,
) -> Result<(
    PaneCreateParams,
    Option<crate::agents::mode_ceiling::ModeCeiling>,
)> {
    let mut permission_mode = None;
    let mut ceiling = None;
    if params.mode == ChiefPaneMode::Agent {
        let mut preset = TaskExecutor {
            workspace_default: false,
            harness: params.harness.clone(),
            model: params.model.clone(),
            effort: params.effort.clone(),
            permission_mode: params.permission_mode.clone(),
        };
        ceiling = core.cap_opened_pane_mode(actor, &mut preset)?;
        core.require_person_for_full_access(&actor.role, [preset.permission_mode.as_deref()])?;
        permission_mode = preset.permission_mode;
    }
    Ok((create_params(workspace, params, permission_mode), ceiling))
}

fn create_params(
    workspace: &str,
    params: &AgentPaneOpenParams,
    permission_mode: Option<String>,
) -> PaneCreateParams {
    PaneCreateParams {
        workspace_id: workspace.to_owned(),
        mode: match params.mode {
            ChiefPaneMode::Agent => PaneMode::Agent,
            ChiefPaneMode::Terminal => PaneMode::Terminal,
            ChiefPaneMode::Editor => PaneMode::Editor,
        },
        cwd: None,
        name: params.name.clone(),
        cols: None,
        rows: None,
        idempotency_key: params.idempotency_key.clone(),
        harness: params.harness.clone(),
        model: params.model.clone(),
        effort: params.effort.clone(),
        permission_mode,
        acknowledged_package: None,
        url: None,
        incognito: None,
        path: params.path.clone(),
        writing_kind: None,
        writing_section: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{agents::state::Phase, offload::Offload, test_panes, test_paths};
    use serde_json::json;
    use soyeht_protocol::{ErrorKind, HarnessLaunch};
    use std::path::PathBuf;

    fn chief_core() -> (Core, PathBuf, test_paths::Folder, String) {
        let (mut core, dir) = test_panes::core_with_workspace("workspace");
        test_panes::insert_agent_pane(&mut core, &dir, "chief", "workspace");
        let conn = test_panes::connect_as(&mut core, Role::Chief, None);
        let client = core.clients.get_mut(&conn).unwrap();
        client.scope = "agent:chief".into();
        client.actor.as_mut().unwrap().pane_id = Some("chief".into());
        let folder = test_paths::Folder::new(dir.clone());
        (core, dir, folder, conn)
    }

    fn fake_executable(dir: &Path, name: &str) -> PathBuf {
        let path = dir
            .join(name)
            .with_extension(std::env::consts::EXE_EXTENSION);
        std::fs::write(&path, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    fn add_custom(dir: &Path, id: &str, name: &str, command: &Path) {
        let launch = HarnessLaunch {
            id: id.into(),
            name: name.into(),
            command: command.to_string_lossy().into(),
            args: Vec::new(),
            version: "1".into(),
            environment: None,
        };
        super::super::registry::create_custom(dir, launch).unwrap();
    }

    fn open_agent(core: &mut Core, chief: &str, harness: &str, key: &str) -> Offload {
        let req = json!({
            "jsonrpc": "2.0", "id": 1, "method": method::AGENT_PANE_OPEN,
            "params": {"mode": "agent", "harness": harness, "idempotencyKey": key},
        });
        let Outcome::Offload(offload) = core.dispatch(chief, req).unwrap() else {
            panic!("agent.pane.open must offload harness lookup for {harness}");
        };
        offload
    }

    fn track_phase(core: &mut Core, pane: &str, id: &str, phase: Phase) {
        let mut state = test_panes::ready_agent_state();
        state.launch.id = id.into();
        state.phase = phase;
        core.agents.track(pane.into(), state);
    }

    #[test]
    fn chief_agent_pane_open_never_reads_catalogue_or_probes_under_the_lock() {
        let (mut core, dir, _folder, chief) = chief_core();
        let registry_file = dir.join("harnesses.json");
        std::fs::write(&registry_file, b"not json").unwrap();
        let offload = {
            let _forbid = soyeht_process::forbid("pane_open");
            open_agent(&mut core, &chief, "My Agent", "off-lock")
        };
        std::fs::remove_file(&registry_file).unwrap();
        let bin = fake_executable(&dir, "fake-agent");
        add_custom(&dir, "my-agent", "My Agent", &bin);
        track_phase(&mut core, "ready-peer", "my-agent", Phase::Ready);
        let (_, work, _) = offload.into_parts();
        let apply = work();
        // Break the catalogue and binary before apply: nothing under the lock reads them.
        std::fs::write(&registry_file, b"not json").unwrap();
        std::fs::remove_file(&bin).unwrap();
        let _forbid = soyeht_process::forbid("pane_open");
        let Outcome::Reply(reply) = apply(&mut core).unwrap() else {
            panic!("expected reply after offload");
        };
        assert!(reply["paneId"].as_str().is_some());
    }

    #[test]
    fn chief_agent_pane_open_keeps_errors_for_bad_harnesses_and_resolves_ready_twin() {
        let (mut core, dir, _folder, chief) = chief_core();
        let bin = fake_executable(&dir, "fake-twin");
        add_custom(&dir, "missing-h", "missing-h", &dir.join("nope"));
        add_custom(&dir, "signin-h", "signin-h", &bin);
        add_custom(&dir, "twin-a", "Twin", &bin);
        add_custom(&dir, "twin-b", "Twin", &bin);
        track_phase(&mut core, "login-peer", "signin-h", Phase::NeedsLogin);
        for (harness, key) in [
            ("unknown-x", "k1"),
            ("missing-h", "k2"),
            ("signin-h", "k3"),
            ("Twin", "k4"),
        ] {
            let Err(err) = open_agent(&mut core, &chief, harness, key).run_inline(&mut core) else {
                panic!("expected HarnessUnavailable for {harness}");
            };
            assert_eq!(
                errors::kind(&err),
                ErrorKind::HarnessUnavailable,
                "{harness}"
            );
        }
        track_phase(&mut core, "twin-peer", "twin-b", Phase::Ready);
        let reply = open_agent(&mut core, &chief, "Twin", "k5")
            .run_inline(&mut core)
            .unwrap();
        assert!(matches!(reply, Outcome::Reply(_)));
    }
}
