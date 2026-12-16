//! `agent.pane.open`: the chief of a workspace opens a pane in its own workspace (ADR 0182,
//! contract 23). An agent, a terminal or an editor pane is made by the same code as the person's
//! `pane.create`; the pane is announced by the `pane.created` event that every client already
//! draws, which carries the chief as its actor. A web pane is `web.open`'s.

use super::{methods::message_retry_after, state::State};
use crate::{
    core::Core,
    dispatch::Outcome,
    errors::{self, Result},
    model,
    panes::Extras,
    ports::StorePort,
};
use serde_json::{Value, json};
use soyeht_platform::log;
use soyeht_protocol::{
    Actor, AgentPaneOpenParams, AgentPaneOpenResult, ChiefPaneMode, PaneCreateParams, PaneMode,
    Role, TaskExecutor, limits, method,
};
use soyeht_store::agents;
use uuid::Uuid;

/// Opens the pane `raw` asks for in the workspace of the chief bound to `connection`.
pub(crate) fn open(core: &mut Core, connection: &str, raw: &Value) -> Result<Outcome> {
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
    if mode == ChiefPaneMode::Agent {
        core.check_agent_pane(connection, &create)?;
    }
    require_room_for_chief(core, &workspace)?;
    count_chief_open(core, &chief)?;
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
    core.create_process_pane(connection, (method::AGENT_PANE_OPEN, raw), &create, extras)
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

/// Refuses the open while the workspace holds as many panes as a chief may fill it to.
fn require_room_for_chief(core: &Core, workspace: &str) -> Result<()> {
    let open = core
        .panes
        .values()
        .filter(|running| !running.stored.closed && running.stored.pane.workspace_id == workspace)
        .count();
    if open >= limits::CHIEF_OPEN_PANES_CEILING {
        return Err(errors::invalid("Workspace pane limit reached"));
    }
    Ok(())
}

/// Counts one open of the chief in the rate window of its messages (`agentMessagesPerWindow` in
/// `agentMessageWindowSec`), under a key of its own, and refuses with the time to wait when the
/// window is full. A call counts when it passed the checks that need no process, whether or
/// not the pane then opens: a loop of failing calls is as much a flood as one of working ones.
fn count_chief_open(core: &mut Core, chief: &str) -> Result<()> {
    let now_ms = core.now_ms();
    let since_ms = now_ms.saturating_sub((limits::AGENT_MESSAGE_WINDOW_SEC as i64) * 1000);
    let times = agents::message_times(&core.store, chief, method::AGENT_PANE_OPEN, since_ms)
        .map_err(errors::storage)?;
    if let Some(retry_after_sec) = message_retry_after(&times, now_ms) {
        return Err(errors::rate_limited(
            "This chief has opened too many panes; wait before opening another",
            retry_after_sec,
        ));
    }
    StorePort::mutate(
        &mut core.store,
        "engine",
        &Uuid::new_v4().to_string(),
        "chief-pane-open-rate",
        |tx| {
            agents::record_message(tx, chief, method::AGENT_PANE_OPEN, now_ms, since_ms)?;
            Ok((json!({}), Vec::new()))
        },
    )
    .map_err(errors::storage)?;
    Ok(())
}
