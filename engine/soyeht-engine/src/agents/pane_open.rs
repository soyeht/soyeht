//! `agent.pane.open`: the chief of a workspace opens a pane in its own workspace (ADR 0182,
//! contract 23). An agent, a terminal or an editor pane is made by the same code as the person's
//! `pane.create`; the pane is announced by the `pane.created` event that every client already
//! draws, which carries the chief as its actor. A web pane is `web.open`'s.

use super::{
    preparation::prepare_harness,
    registry::{self, PreparedHarness},
    state::State,
};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    panes::{Extras, Prepared},
};
use serde_json::Value;
use soyeht_platform::log;
use soyeht_protocol::{
    Actor, AgentPaneOpenParams, AgentPaneOpenResult, ChiefPaneMode, PaneCreateParams, PaneMode,
    Role, TaskExecutor, method,
};

/// Opens the pane `raw` asks for in the workspace of the chief bound to `connection`. The program
/// of an agent's harness is read off the lock (`prepare_harness`) once everything else allows the
/// pane, and the whole request is judged again with it.
pub(crate) fn open(core: &mut Core, connection: &str, raw: &Value) -> Result<Outcome> {
    open_with(core, connection, raw, None)
}

fn open_with(
    core: &mut Core,
    connection: &str,
    raw: &Value,
    prepared: Option<PreparedHarness>,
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
    if let Some(requested) = params
        .harness
        .as_deref()
        .filter(|_| mode == ChiefPaneMode::Agent)
    {
        // Any harness of the catalogue, by its id or by the name people give it ("codex",
        // "Claude Code"), once the person has set it up and signed in to it.
        let harness = super::harness_name::resolve(core, requested)?;
        core.require_harness_ready(&harness)?;
        params.harness = Some(harness);
    }
    let (create, ceiling) = pane_to_open(core, &actor, &workspace, &params)?;
    let prepared = match (mode == ChiefPaneMode::Agent, prepared) {
        (false, _) => Prepared::Shell(None),
        (true, Some(prepared)) => {
            core.check_agent_pane(connection, &create, &prepared)?;
            Prepared::Agent(prepared, None)
        }
        (true, None) => {
            let harness = errors::required(create.harness, "An agent pane needs a harness")?;
            return Ok(prepare_harness(
                core,
                connection,
                method::AGENT_PANE_OPEN,
                raw,
                move |directory| registry::prepare(directory, &harness),
                |core, connection, raw, prepared| open_with(core, connection, raw, Some(prepared)),
            ));
        }
    };
    super::chief_panes::admit(core, &chief, &workspace)?;
    if mode == ChiefPaneMode::Editor {
        let reply = core.editor_pane_create(connection, (method::AGENT_PANE_OPEN, raw), &workspace);
        return reply.map(|reply| log_opened(&mode, Outcome::Reply(reply)));
    }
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
    let create = PaneCreateParams {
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
    };
    Ok((create, ceiling))
}
