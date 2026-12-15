//! The ceiling an agent that dispatches work puts on the permission mode of that work.
//!
//! A chief writes tasks and starts the executors that run them. Like a helper started by an
//! agent, an executor gets the permissions of the agent that started it, never more: the mode
//! of the executor ranks by the `kind` its own harness announces, and it is either below the
//! rank of the chief's mode or the very same mode on the very same harness (a rank groups modes
//! that differ). A pane the chief opens with no task may also run at the chief's rank on another
//! harness (contract 23). A person is not capped. Full access stays a person's decision
//! (`Core::require_person_for_full_access`).
//!
//! The request is checked here, before anything is reserved. The pane then keeps the ceiling
//! (`agents::mode_ceiling`) and checks the mode its harness actually runs each time a session
//! opens, since a harness drops a mode it does not offer and starts in its own.

use super::rules::requested_executor;
use crate::{
    agents::mode_ceiling::ModeCeiling,
    core::Core,
    errors::{self, Result},
};
use soyeht_protocol::{Actor, TaskCreateParams, TaskExecutor};

fn refused() -> errors::Error {
    errors::forbidden_role("An agent cannot start work in a mode above its own")
}

impl Core {
    /// The ceiling the agent bound to `actor` puts on what it starts: the lowest, for an agent
    /// the engine does not know.
    fn dispatcher_ceiling(&self, actor: &Actor, opening_pane: bool) -> ModeCeiling {
        actor
            .pane_id
            .as_deref()
            .and_then(|pane| self.agents.get(pane))
            .map_or_else(ModeCeiling::unknown, |agent| {
                if opening_pane {
                    ModeCeiling::of_opened_pane(&agent.state)
                } else {
                    ModeCeiling::of(&agent.state, false)
                }
            })
    }

    /// Refuses `mode` on `harness` unless it stays within `ceiling`. The mode is ranked by what
    /// a running agent of that harness announces for it (the most permissive when several do);
    /// a mode that harness has not announced cannot be shown to stay within the ceiling.
    fn require_mode_within(&self, ceiling: &ModeCeiling, harness: &str, mode: &str) -> Result<()> {
        let kinds: Vec<_> = self
            .agents
            .values()
            .filter(|agent| agent.state.launch.id == harness)
            .filter_map(|agent| agent.state.options.mode())
            .flat_map(|option| &option.options)
            .filter(|choice| choice.value == mode)
            .map(|choice| choice.kind.as_deref())
            .collect();
        if !kinds.is_empty()
            && kinds
                .iter()
                .all(|kind| ceiling.allows(harness, mode, *kind))
        {
            return Ok(());
        }
        Err(refused())
    }

    /// Refuses a task creation by an agent whose executor asks for a mode above the agent's.
    /// The executor of a task that is not dispatched yet may leave its harness to the claimer,
    /// whose harness announces the modes; such a task cannot name a mode.
    pub(crate) fn require_created_task_within_dispatcher(
        &self,
        actor: &Actor,
        params: &TaskCreateParams,
    ) -> Result<()> {
        if actor.role.is_person() {
            return Ok(());
        }
        let Some(executor) = requested_executor(params) else {
            return Ok(());
        };
        if params.dispatch == Some(true) {
            let mut preset = self.resolve_new_preset(&executor)?;
            return self.cap_preset_mode(actor, &mut preset).map(drop);
        }
        match (&executor.harness, &executor.permission_mode) {
            (_, None) => Ok(()),
            (Some(harness), Some(mode)) => {
                self.require_mode_within(&self.dispatcher_ceiling(actor, false), harness, mode)
            }
            (None, Some(_)) => Err(errors::forbidden_role(
                "Name the harness of the executor to give a task a permission mode",
            )),
        }
    }

    /// Fixes the mode of an executor an agent is about to start, then checks it against the
    /// agent's own, and answers the ceiling the executor's pane keeps. A preset that names no
    /// mode, with no harness default either, would start in a mode that cannot be ranked before
    /// the session announces its modes: it takes the agent's own current mode when the executor
    /// runs on the agent's harness, and is refused otherwise. A person's preset is left as it
    /// is, with no ceiling.
    pub(crate) fn cap_preset_mode(
        &self,
        actor: &Actor,
        preset: &mut TaskExecutor,
    ) -> Result<Option<ModeCeiling>> {
        self.cap_mode(actor, preset, false)
    }

    /// The same for a pane a chief opens with no task (contract 23): a mode that cannot be ranked
    /// yet is not refused, because the pane is held to the ceiling when its session opens
    /// (`agents::mode_ceiling`), and a mode above it is never run. That is the case of a harness no
    /// running agent announces modes for, and of a request that names no mode on a harness other than the
    /// chief's. When a running agent of the harness does announce its modes, they are ranked now:
    /// a named mode above the ceiling, or a harness with no mode within it, is refused before the
    /// pane exists.
    pub(crate) fn cap_opened_pane_mode(
        &self,
        actor: &Actor,
        preset: &mut TaskExecutor,
    ) -> Result<Option<ModeCeiling>> {
        self.cap_mode(actor, preset, true)
    }

    /// The modes the running agents of `harness` announce, when any does.
    fn announced_modes(&self, harness: &str) -> Vec<&soyeht_acp::config::Options> {
        self.agents
            .values()
            .filter(|agent| agent.state.launch.id == harness)
            .map(|agent| &agent.state.options)
            .filter(|options| options.mode().is_some())
            .collect()
    }

    fn cap_mode(
        &self,
        actor: &Actor,
        preset: &mut TaskExecutor,
        rank_when_opened: bool,
    ) -> Result<Option<ModeCeiling>> {
        if actor.role.is_person() {
            return Ok(None);
        }
        let ceiling = self.dispatcher_ceiling(actor, rank_when_opened);
        let named = preset.permission_mode.is_some();
        let announced = preset
            .harness
            .as_deref()
            .map(|harness| self.announced_modes(harness))
            .unwrap_or_default();
        if self.new_pane_mode(preset)?.is_none() {
            let agent = actor
                .pane_id
                .as_deref()
                .and_then(|pane| self.agents.get(pane))
                .map(|agent| &agent.state)
                .filter(|state| preset.harness.as_deref() == Some(state.launch.id.as_str()));
            let Some(mode) = agent.and_then(|state| state.options.current_mode()) else {
                if rank_when_opened {
                    return self.within_when_opened(ceiling, preset, &announced);
                }
                return Err(errors::forbidden_role(
                    "Name a permission mode for the executor; its harness default cannot be checked before it starts",
                ));
            };
            preset.permission_mode = Some(mode.to_owned());
        }
        let (Some(harness), Some(mode)) = (preset.harness.as_deref(), self.new_pane_mode(preset)?)
        else {
            return Err(refused());
        };
        if rank_when_opened && announced.is_empty() {
            return Ok(Some(ceiling));
        }
        let ranked = self.require_mode_within(&ceiling, harness, &mode);
        if rank_when_opened && ranked.is_err() {
            return Err(refused_with_modes(&ceiling, harness, &announced, named));
        }
        ranked?;
        Ok(Some(ceiling))
    }

    /// A pane that starts in its harness's own mode: refused when the harness has announced its
    /// modes and none stays within the ceiling, otherwise held to the ceiling when it opens.
    fn within_when_opened(
        &self,
        ceiling: ModeCeiling,
        preset: &TaskExecutor,
        announced: &[&soyeht_acp::config::Options],
    ) -> Result<Option<ModeCeiling>> {
        let harness = preset.harness.as_deref().unwrap_or_default();
        if announced.is_empty()
            || announced
                .iter()
                .any(|options| ceiling.best(harness, options).is_some())
        {
            return Ok(Some(ceiling));
        }
        Err(refused_with_modes(&ceiling, harness, announced, false))
    }
}

/// The refusal of a pane a chief opens, with the modes of `harness` the chief may give, so the
/// next call is right: none is a harness the chief cannot open at its own mode. `named` is
/// whether the chief named the mode: when it did not, the mode refused is the harness default
/// (a person's setting, or the one the harness starts in), and leaving the mode out changes
/// nothing, so the text does not say to.
fn refused_with_modes(
    ceiling: &ModeCeiling,
    harness: &str,
    announced: &[&soyeht_acp::config::Options],
    named: bool,
) -> errors::Error {
    let mut within: Vec<&str> = Vec::new();
    for choice in announced
        .iter()
        .filter_map(|options| options.mode())
        .flat_map(|option| &option.options)
        .filter(|choice| ceiling.allows(harness, &choice.value, choice.kind.as_deref()))
    {
        if !within.contains(&choice.value.as_str()) {
            within.push(&choice.value);
        }
    }
    if within.is_empty() {
        return errors::forbidden_role(format!(
            "No permission mode of {harness} is within your own, so you cannot open it; \
             tell the person, who can open it or give you a higher mode"
        ));
    }
    let modes = within.join(", ");
    errors::forbidden_role(if named {
        format!(
            "That permission mode is not within your own on {harness}. \
             Modes you may give: {modes}"
        )
    } else {
        format!(
            "The default permission mode of {harness} is not within your own. \
             Name one you may give in permissionMode: {modes}"
        )
    })
}

#[cfg(test)]
mod tests;
