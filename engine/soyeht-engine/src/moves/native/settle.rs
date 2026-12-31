//! What became of a session a move placed (contract 26, section 6.2): the harness loads it by id
//! when the agent starts, and a harness that cannot read it starts a new session instead, which
//! the engine already says (`pane.session_lost`). The tick reads the pane and tells the move: a
//! session that is the one the move placed ends the watch; one that is another says the move
//! continued from the package after all (`native_lost`), so the person is not told the
//! conversation has its own memory when it has not.

use crate::{
    agents::{
        Changes,
        state::{MovedSession, Phase},
    },
    core::Core,
    errors::{self, Result},
    moves::status,
};
use soyeht_store::moves;

/// What the pane says of the session the move placed.
enum Found {
    /// The agent has not started yet: the harness has not had its say.
    Waiting,
    /// The harness runs the session the move placed.
    Loaded,
    /// The harness runs another session.
    Lost,
}

fn found(core: &Core, pane: &str, moved: &MovedSession) -> Found {
    let Some(agent) = core.agents.get(pane) else {
        return Found::Waiting;
    };
    // Until the agent is ready the harness has not had its say: it is loading the session, or
    // opening another after the load failed.
    if agent.state.phase != Phase::Ready {
        return Found::Waiting;
    }
    match agent.state.session_id.as_deref() {
        Some(id) if id == moved.session_id => Found::Loaded,
        _ => Found::Lost,
    }
}

/// The work of the tick for every pane that holds a session a move placed.
pub(crate) fn settle(core: &mut Core) -> Result<()> {
    let waiting: Vec<(String, MovedSession)> = core
        .agents
        .iter()
        .filter_map(|(pane, agent)| Some((pane.clone(), agent.state.moved_session.clone()?)))
        .collect();
    for (pane, moved) in waiting {
        let lost = match found(core, &pane, &moved) {
            Found::Waiting => continue,
            Found::Loaded => false,
            Found::Lost => true,
        };
        let mut saved = core.pane(&pane)?.stored.clone();
        let mut state = core.agent_state(&pane)?;
        state.moved_session = None;
        let mut changes = Changes::default();
        if lost {
            if let Some(arrival) = saved.pane.arrival.as_mut() {
                arrival.continuation = soyeht_protocol::MoveContinuation::Package;
            }
            let held = moves::get(&core.store, &moved.move_id).map_err(errors::storage)?;
            if let Some(mut row) = held {
                row.reason = Some(super::reason::LOST.into());
                row.updated_unix = core.now_unix();
                changes.events.push(status::updated(&row, false)?);
                changes.moves = Some(row);
            }
        }
        core.commit_agent(saved, state, changes, None, serde_json::json!({}))?;
    }
    Ok(())
}
