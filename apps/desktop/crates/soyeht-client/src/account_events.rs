//! The parts of the replica about accounts, switching harness and settings: what the engine says
//! when a switch starts or fails, a configuration change fails, a setting changes, and what the lists the pickers and Preferences draw from hold.

use crate::{
    catalogue::Catalogue,
    preferences::Preferences,
    readiness::{self, Checklist},
    state::{Connection, Effect, State},
    switch::{HarnessSwitchView, Phase},
};
use serde_json::Value;
use soyeht_protocol::{
    EventName, HarnessEnvironmentIssue, HarnessInfo, PaneConfigFailedEvent,
    PaneHarnessSwitchFailedEvent, PaneHarnessSwitchStartedEvent, PowerStatus, SettingsChangedEvent,
    SkillsListResult,
};

/// The reads of the harness list: those the engine has not answered, and whether the last one
/// it answered could be made.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct HarnessReads {
    unanswered: u32,
    failed: bool,
}

impl HarnessReads {
    /// Takes one answer. The engine answers the reads in the order they were sent, so only the
    /// answer that leaves none unanswered is the newest read's; an older one is dropped, as the
    /// Mac drops the load of an older generation.
    fn answer_is_newest(&mut self) -> bool {
        self.unanswered = self.unanswered.saturating_sub(1);
        self.unanswered == 0
    }
}

/// What a picker that has no harness to list says of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HarnessList {
    /// It has not arrived, or it is being read again.
    Loading,
    /// The last read failed: it can be asked for again.
    Failed,
    /// The engine listed it.
    Arrived,
}

impl State {
    /// The harnesses that can start a pane now.
    pub fn available_harnesses(&self) -> impl Iterator<Item = &HarnessInfo> {
        self.harnesses.iter().filter(|harness| harness.available)
    }

    /// What a picker that offers every harness but `excluding` says when it has none to list
    /// (the Mac's `HarnessPickerModel.contentState`). A failed read is told only while there is
    /// a connection to read over.
    pub fn harness_list(&self, excluding: Option<&str>) -> HarnessList {
        let none = self
            .harnesses
            .iter()
            .all(|harness| Some(harness.id.as_str()) == excluding);
        let connected = matches!(self.connection, Connection::Connected);
        let reads = self.harness_reads;
        if none && reads.unanswered > 0 {
            HarnessList::Loading
        } else if none && connected && reads.failed {
            HarnessList::Failed
        } else if self.harnesses_loaded {
            HarnessList::Arrived
        } else {
            HarnessList::Loading
        }
    }

    /// Whether the last read of the harness list failed while connected and no newer read is on
    /// its way, even when an earlier list is still held.
    pub fn harness_refresh_failed(&self) -> bool {
        matches!(self.connection, Connection::Connected)
            && !self.is_reading_harnesses()
            && self.harness_reads.failed
    }

    /// Whether a read of the harness list is on its way.
    pub fn is_reading_harnesses(&self) -> bool {
        self.harness_reads.unanswered > 0
    }

    /// What kept the engine from reading the machine's environment, when it listed the
    /// harnesses last.
    pub fn harness_environment_issue(&self) -> Option<&HarnessEnvironmentIssue> {
        self.harness_environment_issue.as_ref()
    }

    /// The harnesses have been asked for: [`Engine::send_for`](crate::Engine::send_for) says so.
    pub(crate) fn harness_read_started(&mut self) {
        self.harness_reads.unanswered = self.harness_reads.unanswered.saturating_add(1);
    }

    /// A read the queue refused was never made. One still under way says how the list goes.
    pub(crate) fn harness_read_refused(&mut self) {
        if self.harness_reads.unanswered == 0 {
            self.harness_reads.failed = true;
        }
    }

    pub(crate) fn harness_read_failed(&mut self) -> Vec<Effect> {
        if self.harness_reads.answer_is_newest() {
            self.harness_reads.failed = true;
        }
        Vec::new()
    }

    pub(crate) fn harnesses_read(
        &mut self,
        harnesses: Vec<HarnessInfo>,
        environment_issue: Option<HarnessEnvironmentIssue>,
    ) {
        if !self.harness_reads.answer_is_newest() {
            return;
        }
        self.harnesses = harnesses;
        self.harnesses_loaded = true;
        self.harness_reads.failed = false;
        self.harness_environment_issue = environment_issue;
    }

    /// Keeps the models read for `harness`, or why they could not be read.
    pub(crate) fn catalogue_read(
        &mut self,
        harness: String,
        read: Result<Catalogue, String>,
    ) -> Vec<Effect> {
        match read {
            Ok(catalogue) => {
                self.catalogue_failures.remove(&harness);
                self.catalogues.insert(harness, catalogue);
            }
            Err(reason) => {
                self.catalogue_failures.insert(harness, reason);
            }
        }
        Vec::new()
    }

    /// The models and options of a harness, once the engine has listed them.
    pub fn catalogue(&self, harness: &str) -> Option<&Catalogue> {
        self.catalogues.get(harness)
    }

    /// Why the models of a harness could not be read, while they cannot.
    pub fn catalogue_failure(&self, harness: &str) -> Option<&str> {
        self.catalogue_failures.get(harness).map(String::as_str)
    }

    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }

    /// The user's skills, once the engine has listed them.
    pub fn skills(&self) -> Option<&SkillsListResult> {
        self.skills.get("")
    }

    /// The readiness checklist: the engine's answer, once there is one, and whether there is a
    /// connection to the engine at all.
    pub fn readiness(&self) -> Checklist {
        readiness::checklist(
            matches!(self.connection, Connection::Connected),
            self.readiness.as_ref(),
        )
    }

    /// Events about accounts, switching and settings. Unknown names change nothing.
    pub(crate) fn account_notification(
        &mut self,
        name: EventName,
        params: Value,
    ) -> serde_json::Result<Vec<Effect>> {
        Ok(match name {
            EventName::PaneHarnessSwitchStarted => {
                let event = serde_json::from_value::<PaneHarnessSwitchStartedEvent>(params)?;
                self.record_switch(
                    &event.pane_id,
                    event.from_harness,
                    event.to_harness,
                    Phase::Switching,
                );
                Vec::new()
            }
            EventName::PaneHarnessSwitchFailed => {
                let event = serde_json::from_value::<PaneHarnessSwitchFailedEvent>(params)?;
                self.record_switch(
                    &event.pane_id,
                    event.from_harness,
                    event.to_harness,
                    Phase::Failed,
                );
                if let Some(switch) = self
                    .agents
                    .get_mut(&event.pane_id)
                    .and_then(|view| view.harness_switch.as_mut())
                {
                    switch.reason = Some(event.reason);
                    switch.restored = event.restored;
                }
                Vec::new()
            }
            EventName::PaneConfigFailed => {
                let event = serde_json::from_value::<PaneConfigFailedEvent>(params)?;
                self.set_notice(&event.pane_id, event.reason);
                Vec::new()
            }
            EventName::SkillsChanged | EventName::PaneCommandsChanged => {
                self.slash_notification(name, params)?
            }
            EventName::SettingsChanged => {
                let event = serde_json::from_value::<SettingsChangedEvent>(params)?;
                self.preferences.apply(&event.key, &event.value);
                self.keep_awake.setting_changed(&event.key, &event.value);
                Vec::new()
            }
            EventName::PowerChanged => {
                self.keep_awake
                    .changed(serde_json::from_value::<PowerStatus>(params)?);
                Vec::new()
            }
            _ => Vec::new(),
        })
    }

    pub(crate) fn record_switch(&mut self, pane_id: &str, from: String, to: String, phase: Phase) {
        if let Some(view) = self.agents.get_mut(pane_id) {
            view.harness_switch = Some(HarnessSwitchView {
                from,
                to,
                phase,
                reason: None,
                restored: false,
            });
            if phase == Phase::Switching {
                view.switches_started = view.switches_started.wrapping_add(1);
            }
            // The engine took the request: what became of it is what the pane says.
            view.switch_request = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Event, testing::state_with_agent as state_with};
    use serde_json::json;

    fn notify(state: &mut State, name: EventName, params: Value) -> Vec<Effect> {
        state.apply(Event::Notification { name, params })
    }

    fn event(fields: Value) -> Value {
        let mut base = json!({"eventId": "1", "at": "2026-10-01T00:00:00Z", "paneId": "a"});
        for (key, field) in fields.as_object().into_iter().flatten() {
            base[key] = field.clone();
        }
        base
    }

    #[test]
    fn a_switch_is_followed_from_its_start_to_its_end_or_failure() {
        let mut state = state_with(json!({}));
        let switch = |from: &str, to: &str| event(json!({"fromHarness": from, "toHarness": to}));
        notify(
            &mut state,
            EventName::PaneHarnessSwitchStarted,
            switch("claude", "codex"),
        );
        let started = state
            .agent("a")
            .and_then(|view| view.harness_switch.clone());
        assert_eq!(
            started.map(|view| (view.to, view.phase)),
            Some(("codex".into(), Phase::Switching))
        );

        let done = event(json!({
            "fromHarness": "claude", "toHarness": "codex", "newSessionId": "s", "markerSeq": "4",
        }));
        let effects = notify(&mut state, EventName::PaneHarnessSwitchDone, done);
        assert_eq!(
            effects,
            [Effect::LoadTranscript {
                pane_id: "a".into(),
                epoch: 0
            }]
        );
        assert_eq!(
            state
                .agent("a")
                .and_then(|view| view.harness_switch.as_ref().map(|v| v.phase)),
            Some(Phase::Restarted)
        );

        let failed = event(json!({
            "fromHarness": "claude", "toHarness": "codex", "reason": "Not signed in.",
            "restored": true,
        }));
        notify(&mut state, EventName::PaneHarnessSwitchFailed, failed);
        let view = state.agent("a");
        assert_eq!(
            view.and_then(|view| view.harness_switch.as_ref()).map(|v| (
                v.phase,
                v.reason.clone(),
                v.restored
            )),
            Some((Phase::Failed, Some("Not signed in.".into()), true))
        );
        // The pane's card says it, so the note at the top of the transcript does not.
        assert_eq!(view.and_then(|view| view.notice.as_deref()), None);
    }

    #[test]
    fn a_switch_that_was_running_when_the_client_connected_is_still_running() {
        let state =
            state_with(json!({"harnessSwitch": {"fromHarness": "claude", "toHarness": "codex"}}));
        let running = state
            .agent("a")
            .and_then(|view| view.harness_switch.as_ref());
        assert_eq!(running.map(|view| view.phase), Some(Phase::Switching));
    }

    #[test]
    fn settings_and_catalogues_land_where_the_pickers_read_them() {
        let mut state = state_with(json!({}));
        notify(
            &mut state,
            EventName::SettingsChanged,
            event(json!({"key": "harness.preferredId", "value": "codex"})),
        );
        assert_eq!(
            state.preferences().preferred_harness.as_deref(),
            Some("codex")
        );

        assert!(state.catalogue("codex").is_none());
        state.apply(Event::CatalogueFailed {
            harness: "codex".into(),
            reason: "timed out".into(),
        });
        assert_eq!(state.catalogue_failure("codex"), Some("timed out"));
        let catalogue = Catalogue {
            models: Vec::new(),
            options: Vec::new(),
            source: soyeht_protocol::ModelListSource::NotProbed,
        };
        state.apply(Event::Catalogue {
            harness: "codex".into(),
            catalogue,
        });
        assert!(state.catalogue("codex").is_some());
        assert_eq!(state.catalogue_failure("codex"), None);
    }

    #[test]
    fn a_change_to_the_skills_reloads_them_only_once_they_were_loaded() {
        let mut state = state_with(json!({}));
        let changed = || event(json!({"scope": "user"}));
        assert_eq!(notify(&mut state, EventName::SkillsChanged, changed()), []);
        let listing = serde_json::from_value(json!({"items": [], "userDirectory": "/skills"}));
        state.apply(Event::Skills {
            workspace_id: None,
            listing: listing.unwrap(),
        });
        assert_eq!(
            notify(&mut state, EventName::SkillsChanged, changed()),
            [Effect::LoadSkills(None)]
        );
    }

    #[test]
    fn a_harness_list_that_could_not_be_read_says_so_until_it_is_asked_for_again() {
        let mut state = crate::testing::connected(&[]);
        assert_eq!(state.harness_list(None), HarnessList::Loading);
        state.harness_read_started();
        state.apply(Event::HarnessesFailed);
        assert_eq!(state.harness_list(None), HarnessList::Failed);
        state.harness_read_started();
        assert_eq!(state.harness_list(None), HarnessList::Loading);
        state.apply(Event::Harnesses(Vec::new(), None));
        assert_eq!(state.harness_list(None), HarnessList::Arrived);
        // The engine listed none: a later read that fails is told over the empty list.
        state.apply(Event::HarnessesFailed);
        assert_eq!(state.harness_list(None), HarnessList::Failed);
        // With no connection there is nothing to read over, and nothing to blame.
        let mut unconnected = State::default();
        unconnected.apply(Event::HarnessesFailed);
        assert_eq!(unconnected.harness_list(None), HarnessList::Loading);
    }

    #[test]
    fn only_the_answer_of_the_newest_read_is_taken() {
        let mut state = crate::testing::connected(&[]);
        state.harness_read_started();
        state.harness_read_started();
        // The older read failed while the newer one runs: nothing to say of it.
        state.apply(Event::HarnessesFailed);
        assert_eq!(state.harness_list(None), HarnessList::Loading);
        state.apply(Event::Harnesses(Vec::new(), None));
        assert_eq!(state.harness_list(None), HarnessList::Arrived);
        // What an older read listed is not taken either.
        state.harness_read_started();
        state.harness_read_started();
        let issue = Some(HarnessEnvironmentIssue::ProbeFailed);
        state.apply(Event::Harnesses(Vec::new(), issue));
        assert_eq!(state.harness_environment_issue(), None);
        state.apply(Event::HarnessesFailed);
        assert_eq!(state.harness_list(None), HarnessList::Failed);
    }

    #[test]
    fn a_connection_that_drops_in_the_middle_of_a_read_leaves_nothing_behind() {
        let mut state = crate::testing::connected(&[]);
        state.harness_read_started();
        state.apply(Event::Disconnected("gone".into()));
        // The read fails with the connection: there is nothing to read over, and nothing to blame.
        state.apply(Event::HarnessesFailed);
        assert_eq!(state.harness_list(None), HarnessList::Loading);
        // The read of the new connection is the only one waited for.
        state.apply(Event::Connected(Default::default()));
        state.harness_read_started();
        state.apply(Event::Harnesses(Vec::new(), None));
        assert_eq!(state.harness_list(None), HarnessList::Arrived);
    }

    #[test]
    fn a_failed_read_keeps_the_harnesses_already_listed() {
        let mut state = crate::testing::connected(&[]);
        let harness = serde_json::from_value(json!({"id": "h1", "name": "h1", "available": true,
            "capabilities": [], "options": [], "authMethods": []}));
        let issue = HarnessEnvironmentIssue::ProbeTimedOut;
        state.apply(Event::Harnesses(
            vec![harness.unwrap()],
            Some(issue.clone()),
        ));
        state.apply(Event::HarnessesFailed);
        assert_eq!(state.harnesses().len(), 1);
        assert_eq!(state.harness_list(None), HarnessList::Arrived);
        assert!(state.harness_refresh_failed());
        // A picker that may not offer the one harness held has nothing else to show.
        assert_eq!(state.harness_list(Some("h1")), HarnessList::Failed);
        assert_eq!(state.harness_environment_issue(), Some(&issue));
        // Starting a retry hides the failure banner while the read is unanswered.
        state.harness_read_started();
        assert!(!state.harness_refresh_failed());
        // A read that found no trouble takes the trouble back.
        state.apply(Event::Harnesses(Vec::new(), None));
        assert!(!state.harness_refresh_failed());
        assert_eq!(state.harness_environment_issue(), None);
    }
}
