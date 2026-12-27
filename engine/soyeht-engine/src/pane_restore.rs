//! Puts the panes the database holds back in the engine when it starts.

use crate::{
    core::Core,
    errors::{self, Result},
    model::{self, RunningPane, StoredPane},
    ports::StorePort,
    screen::Screen,
};
use serde_json::{Value, json};
use soyeht_platform::log;
use std::path::Path;
use uuid::Uuid;

/// The screen of a pane read from the database. Nobody reads the output of a closed pane, so its
/// segment files are not opened. History that is damaged, or cannot be read, never keeps the engine
/// from starting: what can be read is restored (contract 07, section 5).
fn restored_screen(directory: &Path, stored: &StoredPane) -> Screen {
    if stored.closed {
        return Screen::closed();
    }
    let pane = &stored.pane.pane_id;
    let folder = directory.join("sessions").join(pane);
    let screen = match Screen::open(&folder, stored.pane.record) {
        Ok(screen) => screen,
        Err(error) => {
            log::failure_with(
                "engine.pane_history_unavailable",
                &[("paneId", pane)],
                &error,
            );
            return Screen::in_memory(&folder, stored.pane.record);
        }
    };
    if let Some(damage) = screen.damage() {
        let recorded = screen.records().to_string();
        let files = damage.files.to_string();
        let mut fields = vec![
            ("paneId", pane.as_str()),
            ("kind", &damage.kind),
            ("files", &files),
            ("recorded", &recorded),
        ];
        fields.extend(
            damage
                .refusal
                .as_deref()
                .map(|refusal| ("refusal", refusal)),
        );
        log::event("engine.pane_history_damaged", &fields);
    }
    screen
}

impl Core {
    pub(crate) fn restore_agent(
        &mut self,
        stored: &StoredPane,
    ) -> Result<crate::agents::state::State> {
        let pane = &stored.pane.pane_id;
        let mut state: crate::agents::state::State = self
            .store
            .agent_runtime(pane)
            .map_err(errors::storage)?
            .ok_or_else(|| errors::internal("Agent pane has no checkpoint"))?;
        // Older checkpoints encoded sign-in solely in the phase.
        let repaired_auth =
            state.phase == crate::agents::state::Phase::NeedsLogin && !state.auth_required;
        state.auth_required |= repaired_auth;
        // A pane saved under an older pin of a locked adapter starts the catalogue's now (the
        // saved package would be started through `npx`, unlocked), and saves it.
        let moved = crate::agents::launch_refresh::refreshed_launch(&self.directory, &state.launch);
        let refreshed = moved.is_some();
        if let Some(launch) = moved {
            log::event("engine.agent_launch_refreshed", &[("harness", &launch.id)]);
            state.launch = launch;
        }
        if state.ensure_binding()? || repaired_auth || refreshed {
            StorePort::mutate(
                &mut self.store,
                "engine-agent",
                &Uuid::new_v4().to_string(),
                "agent.binding.repair",
                |change| {
                    soyeht_store::agents::save_runtime(
                        change,
                        pane,
                        stored.pane.generation,
                        &state,
                    )?;
                    Ok((json!({}), Vec::new()))
                },
            )
            .map_err(errors::storage)?;
        }
        state.restart_draft_hold(self.now_ms());
        state.restore_queue(self.store.agent_queue(pane).map_err(errors::storage)?);
        // An older build could leave a queue held with only the engine's package in it, which no
        // client shows. A harness switch that was running gives the queue back itself.
        if state.only_packages_wait() && state.harness_switch.is_none() {
            state.queue_paused = false;
        }
        Ok(state)
    }

    pub(crate) fn restore_panes(&mut self, directory: &Path) -> Result<()> {
        for mut stored in model::panes(&self.store)? {
            if crate::terminal_status::clear_restored(&mut stored) {
                let told = crate::core::state_event(&stored)?;
                StorePort::mutate(
                    &mut self.store,
                    "engine",
                    &Uuid::new_v4().to_string(),
                    "pane.osc.clear",
                    |change| {
                        crate::core::write_pane(change, &stored)?;
                        Ok((json!({}), vec![told]))
                    },
                )
                .map_err(errors::storage)?;
            }
            let mut screen = restored_screen(directory, &stored);
            if stored.pane.mode == soyeht_protocol::PaneMode::Agent {
                let state = self.restore_agent(&stored)?;
                self.agents.track(stored.pane.pane_id.clone(), state);
            }
            if stored.pane.mode == soyeht_protocol::PaneMode::Terminal
                && let Some(value) = self
                    .store
                    .pane_launch::<Value>(&stored.pane.pane_id)
                    .map_err(errors::storage)?
                && let Some(session) =
                    crate::terminal_harness::TerminalHarnessSession::decode(value)?
            {
                if session.spawn.instance_key != stored.instance_key
                    || session.spawn.generation != stored.pane.generation
                {
                    return Err(errors::internal(
                        "Stored terminal harness session does not match its pane generation",
                    ));
                }
                self.terminal_harnesses
                    .insert(stored.pane.pane_id.clone(), session);
            }
            if self.terminal_harnesses.contains_key(&stored.pane.pane_id)
                && stored.pane.state != soyeht_protocol::PaneState::Dead
            {
                // Without it a look sees nothing until the program draws again.
                errors::log_if_failed("engine.screen_recall_failed", screen.recall());
            }
            self.panes
                .insert(stored.pane.pane_id.clone(), RunningPane { stored, screen });
        }
        // What a harness that goes on running was told before is gone: its screen is looked at.
        let harnesses: Vec<String> = self.terminal_harnesses.keys().cloned().collect();
        for pane in harnesses {
            crate::rendered_view::found_running(self, &pane);
        }
        // The logs of harness processes whose panes are gone are not kept.
        crate::terminal_harness::sweep_logs(
            directory,
            self.terminal_harnesses
                .iter()
                .filter(|(id, _)| self.panes.get(*id).is_some_and(|pane| !pane.stored.closed))
                .filter_map(|(_, session)| session.conversation_log()),
        );
        Ok(())
    }

    /// Removes the damaged files that were set aside for the pane `id`, which closed. The files of
    /// its history stay.
    pub(crate) fn remove_damaged_history(&mut self, id: &str) {
        let running = self.panes.get_mut(id);
        if !running.is_some_and(|running| running.screen.take_damaged_files()) {
            return;
        }
        let folder = self.directory.join("sessions").join(id);
        let queued = self.spawn_background(
            format!("pane.damaged:{id}"),
            move || soyeht_store::segments::remove_set_aside(&folder).map_err(errors::io),
            |_, removed| {
                errors::log_if_failed("engine.damaged_history_not_removed", removed);
                Ok(())
            },
        );
        errors::log_if_failed("engine.damaged_history_not_removed", queued);
    }
}

#[cfg(test)]
mod tests;
