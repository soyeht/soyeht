//! What a pane says about a switch of agent, and where this window's request of one stands. The
//! words are the Mac's (`contracts/vectors/harness-switch.json`, which both clients pass).

use super::{HarnessSwitchView, Phase};
use crate::{Command, harness_picker, state::State};
use soyeht_protocol::{HarnessInfo, client_policy};

/// Where the request of a switch from this window stands: its answer comes only when the switch
/// is over, so this is what keeps a second press from asking again, and what holds the reason of a
/// request the engine did not take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Sent,
    Refused(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Starting,
    Failed,
}

/// What an agent pane says above its composer about its last switch: that the other agent is
/// starting, or that it could not be. A switch that ended well says nothing here, the handover
/// marker is in the conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub kind: StatusKind,
    pub title: String,
    /// What happens to a message meanwhile, or the engine's reason for the failure.
    pub detail: Option<String>,
}

pub fn status(view: Option<&HarnessSwitchView>, harnesses: &[HarnessInfo]) -> Option<Status> {
    let view = view?;
    match view.phase {
        Phase::Switching => {
            let (target, _) =
                harness_picker::chip_title(harnesses, &view.from, Some(&view.to), None);
            Some(Status {
                kind: StatusKind::Starting,
                title: client_policy::HARNESS_SWITCH_STARTING.replace("{agent}", &target),
                detail: Some(client_policy::HARNESS_SWITCH_STARTING_DETAIL.to_owned()),
            })
        }
        Phase::Failed => Some(Status {
            kind: StatusKind::Failed,
            title: if view.restored {
                client_policy::HARNESS_SWITCH_FAILED_RESTORED
            } else {
                client_policy::HARNESS_SWITCH_FAILED
            }
            .to_owned(),
            detail: view.reason.clone(),
        }),
        Phase::Restarted => None,
    }
}

impl State {
    /// What the pane says about its last switch.
    pub fn switch_status(&self, pane_id: &str) -> Option<Status> {
        let view = self.agent(pane_id)?.harness_switch.as_ref();
        status(view, self.harnesses())
    }

    /// Whether the engine is switching the pane, when it takes no message and no change.
    pub fn is_switching(&self, pane_id: &str) -> bool {
        HarnessSwitchView::is_switching(
            self.agent(pane_id)
                .and_then(|view| view.harness_switch.as_ref()),
        )
    }

    /// The request that changes an option of the pane's agent (model, effort, permissions).
    /// `None` while the pane switches agent, when the engine takes no change, whether it was
    /// picked in a menu that was already open or typed.
    pub fn config_change(&self, pane_id: &str, config_id: &str, value: &str) -> Option<Command> {
        (!self.is_switching(pane_id)).then(|| Command::SetConfig {
            pane_id: pane_id.to_owned(),
            config_id: config_id.to_owned(),
            value: value.to_owned(),
        })
    }

    /// The person read why a switch failed.
    pub fn dismiss_switch_failure(&mut self, pane_id: &str) {
        if let Some(view) = self.agents.get_mut(pane_id)
            && view
                .harness_switch
                .as_ref()
                .is_some_and(|switch| switch.phase == Phase::Failed)
        {
            view.harness_switch = None;
        }
    }

    /// The request of a switch left for the engine.
    pub fn switch_sent(&mut self, pane_id: &str) {
        self.dismiss_switch_failure(pane_id);
        if let Some(view) = self.agents.get_mut(pane_id) {
            view.switch_request = Some(Request::Sent);
        }
    }

    /// Whether a request of a switch of the pane waits for the engine.
    pub fn switch_is_sent(&self, pane_id: &str) -> bool {
        self.agent(pane_id)
            .is_some_and(|view| view.switch_request == Some(Request::Sent))
    }

    /// Why the engine did not take the last request of a switch of the pane.
    pub fn switch_refusal(&self, pane_id: &str) -> Option<&str> {
        match self.agent(pane_id)?.switch_request.as_ref()? {
            Request::Refused(reason) => Some(reason),
            Request::Sent => None,
        }
    }

    /// The person moved on: the popover opened again, or another harness was picked.
    pub fn clear_switch_refusal(&mut self, pane_id: &str) {
        if self.switch_refusal(pane_id).is_some()
            && let Some(view) = self.agents.get_mut(pane_id)
        {
            view.switch_request = None;
        }
    }

    /// The engine did not take the request, so no switch started. The window's failure line says
    /// why until the popover that asked takes it over (`State::keep_refusal_in_popover`).
    pub(crate) fn switch_refused(&mut self, pane_id: &str, cause: &str, reason: String) {
        if let Some(view) = self.agents.get_mut(pane_id) {
            view.switch_request = Some(Request::Refused(reason.clone()));
        }
        self.report_failure(crate::state::problem::kind::REQUEST_FAILED, cause, reason);
    }

    /// The popover of `pane_id` is open and says the refusal itself.
    pub fn keep_refusal_in_popover(&mut self, pane_id: &str) {
        if self
            .switch_refusal(pane_id)
            .is_some_and(|reason| self.problem() == Some(reason))
        {
            self.dismiss_problem();
        }
    }
}

#[cfg(test)]
mod tests;
