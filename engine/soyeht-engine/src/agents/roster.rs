//! The state the engine keeps for its agents, apart from the store: the running agents, the
//! harness switches in flight, the catalogue epoch and the clients waiting on a native
//! operation. `Core` owns one `Agents` (`core.agents`); what a method needs of it alone is a
//! method here, and what also needs the store, the panes, the clock or the background jobs stays
//! an `impl Core` in the module of its job.
//!
//! Every field is private: it is read and changed through the methods below, so that no code
//! outside this module reaches into a map.

use super::{Running, staging::Staging, state::State, switching::HarnessSwitchRuntime};
use crate::{
    errors::{self, Result},
    model::Waiter,
    tick_due::Next,
};
use std::collections::{BTreeMap, BTreeSet, btree_map};

/// The most clients that wait on one native operation.
const NATIVE_WAITER_LIMIT: usize = 128;

#[derive(Default)]
pub struct Agents {
    /// The agent of each pane that has one, by pane id.
    running: BTreeMap<String, Running>,
    /// The harness switches that have started and not ended, by pane id (ADR 0126).
    switches: BTreeMap<String, HarnessSwitchRuntime>,
    /// Changes with each mutation of the harness catalogue, so a snapshot of it that a worker
    /// built meanwhile is not published stale.
    catalog_epoch: u64,
    /// The clients that wait for a native operation to complete, by the scope and the
    /// idempotency key of the operation.
    native_waiters: BTreeMap<(String, String), Vec<Waiter>>,
    /// The files sent with prompts that are on their way to the disk.
    staging: Staging,
}

impl Agents {
    pub(super) fn staging(&self) -> &Staging {
        &self.staging
    }

    /// Starts to keep the agent of `pane`, whose state is `state`.
    pub(crate) fn track(&mut self, pane: String, state: State) {
        self.running.insert(pane, Running::new(state));
    }

    /// Whether `pane` has an agent.
    pub(crate) fn has(&self, pane: &str) -> bool {
        self.running.contains_key(pane)
    }

    /// Whether `pane` is the terminal of an agent's sign-in, running or awaiting its confirmation.
    pub(crate) fn is_login_terminal(&self, pane: &str) -> bool {
        self.running.values().any(|running| {
            [
                &running.state.login_pane_id,
                &running.state.unconfirmed_login_pane_id,
            ]
            .into_iter()
            .any(|terminal| terminal.as_deref() == Some(pane))
        })
    }

    /// The agent of `pane`, when it has one.
    pub(crate) fn get(&self, pane: &str) -> Option<&Running> {
        self.running.get(pane)
    }

    /// The agent of `pane` to change, when it has one.
    pub(crate) fn get_mut(&mut self, pane: &str) -> Option<&mut Running> {
        self.running.get_mut(pane)
    }

    /// The agent of `pane`, for a caller that needs it to exist: an internal error when it does
    /// not, so a pane that lost its agent stops the request and never the engine.
    pub(crate) fn require(&self, pane: &str) -> Result<&Running> {
        errors::invariant(self.running.get(pane), "Agent runtime disappeared")
    }

    /// The agent of `pane`, in a test that has just made it.
    #[cfg(test)]
    pub(crate) fn agent(&self, pane: &str) -> &Running {
        self.require(pane).expect("the pane has an agent")
    }

    /// Every agent with its pane id, in pane id order.
    pub(crate) fn iter(&self) -> btree_map::Iter<'_, String, Running> {
        self.running.iter()
    }

    /// Every agent, in pane id order.
    pub(crate) fn values(&self) -> btree_map::Values<'_, String, Running> {
        self.running.values()
    }

    /// The panes that have an agent, in id order.
    pub(crate) fn panes(&self) -> Vec<String> {
        self.running.keys().cloned().collect()
    }

    /// What the catalogue epoch is now.
    pub(crate) fn catalog_epoch(&self) -> u64 {
        self.catalog_epoch
    }

    /// The harness switch of `pane`, when it has one in flight.
    pub(crate) fn switch(&self, pane: &str) -> Option<&HarnessSwitchRuntime> {
        self.switches.get(pane)
    }

    pub(crate) fn switch_mut(&mut self, pane: &str) -> Option<&mut HarnessSwitchRuntime> {
        self.switches.get_mut(pane)
    }

    /// Records the harness switch of `pane`, in flight from now on.
    pub(crate) fn set_switch(&mut self, pane: String, runtime: HarnessSwitchRuntime) {
        self.switches.insert(pane, runtime);
    }

    /// Takes the harness switch of `pane` out, to be put back with `set_switch` or dropped.
    pub(crate) fn take_switch(&mut self, pane: &str) -> Option<HarnessSwitchRuntime> {
        self.switches.remove(pane)
    }

    /// The panes with a harness switch in flight.
    pub(crate) fn switch_panes(&self) -> Vec<String> {
        self.switches.keys().cloned().collect()
    }

    /// The processes of the candidates of the switches in flight.
    pub(crate) fn candidate_pids(&self) -> impl Iterator<Item = u32> {
        self.switches
            .values()
            .filter_map(HarnessSwitchRuntime::candidate_pid)
    }

    pub(crate) fn has_switches(&self) -> bool {
        !self.switches.is_empty()
    }

    /// The catalogue changed: a snapshot built before this is stale.
    pub(crate) fn catalog_changed(&mut self) {
        self.catalog_epoch = self.catalog_epoch.wrapping_add(1);
    }

    /// The harnesses the running agents use.
    pub(crate) fn harness_ids(&self) -> BTreeSet<String> {
        self.running
            .values()
            .map(|agent| agent.state.launch.id.clone())
            .collect()
    }

    /// The agents that retired a process and still owe its close. With none, the tick copies no
    /// agent state and sends no request for cleanup.
    pub(crate) fn panes_with_retired_processes(&self) -> Vec<String> {
        self.running
            .iter()
            .filter(|(_, agent)| !agent.state.retired_processes.is_empty())
            .map(|(pane, _)| pane.clone())
            .collect()
    }

    /// When the tick must close the processes the agents retired: when the delay a refusal left
    /// ends, for each agent that owes a close.
    pub(crate) fn retired_processes_due(&self, next: &mut Next, now: i64) {
        for agent in self.running.values() {
            if !agent.state.retired_processes.is_empty() {
                agent.idle.retired_close_next(next, now);
            }
        }
    }

    /// Adds to `owned` the processes the agents hold besides their own: the ones they retired and
    /// the candidate of a harness switch.
    pub(crate) fn extend_owned_instances<'a>(&'a self, owned: &mut BTreeSet<&'a str>) {
        for agent in self.running.values() {
            owned.extend(
                agent
                    .state
                    .retired_processes
                    .iter()
                    .map(|retired| retired.instance_key.as_str()),
            );
            owned.extend(
                agent
                    .state
                    .harness_switch
                    .iter()
                    .map(|switch| switch.candidate_instance_key.as_str()),
            );
        }
    }

    /// Whether a running harness marks `mode` as the one that approves everything.
    pub(crate) fn marks_full_access(&self, mode: &str, kind: &str) -> bool {
        self.running.values().any(|agent| {
            agent.state.options.mode().is_some_and(|option| {
                option
                    .options
                    .iter()
                    .any(|choice| choice.value == mode && choice.kind.as_deref() == Some(kind))
            })
        })
    }

    /// Makes `waiter` wait for the native operation of `scope` and `key`, once.
    pub(crate) fn wait_for_native(
        &mut self,
        scope: String,
        key: String,
        waiter: Waiter,
    ) -> Result<()> {
        let waiters = self.native_waiters.entry((scope, key)).or_default();
        if waiters.iter().any(|known| {
            known.connection == waiter.connection && known.request_id == waiter.request_id
        }) {
            return Ok(());
        }
        if waiters.len() >= NATIVE_WAITER_LIMIT {
            return Err(errors::pane_busy("Native operation waiter limit reached"));
        }
        waiters.push(waiter);
        Ok(())
    }

    /// The clients that wait for the native operation of `scope` and `key`, which no longer waits.
    pub(crate) fn take_native_waiters(&mut self, scope: &str, key: &str) -> Vec<Waiter> {
        self.native_waiters
            .remove(&(scope.to_owned(), key.to_owned()))
            .unwrap_or_default()
    }

    /// Forgets what the connection `id` waited for.
    pub(crate) fn forget_connection(&mut self, id: &str) {
        self.native_waiters.retain(|_, waiters| {
            waiters.retain(|waiter| waiter.connection != id);
            !waiters.is_empty()
        });
        for running in self.running.values_mut() {
            running.draft_holders.remove(id);
        }
    }
}
