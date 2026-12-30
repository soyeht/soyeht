use super::{
    Changes,
    mode_ceiling::{ModeCeiling, Verdict},
    native_error,
    pending::UserOperation,
    purpose::Purpose,
    responses,
    state::{Phase, State},
    transcript,
};
use crate::model::{config_failed, pending};
use crate::{
    core::Core,
    errors::{self, Result},
};
use serde_json::json;
use soyeht_acp::config::{FULL_ACCESS_KIND, Options, PERMISSION_MODE_CATEGORY, Route};
use soyeht_protocol::PaneConfigChangedDraft;
use soyeht_protocol::{
    ConfigChoice, ConfigOperation, ConfigOption, ConfigType, ConfigValue, Role, TranscriptKind,
    TranscriptRole, event,
};
use uuid::Uuid;

/// `State::requested_options` key of the permission mode.
pub const MODE_KEY: &str = "mode";

/// Permission modes the engine enforces itself, only for agents that
/// announce no native modes. Agents with native modes answer their own
/// permission policy; the engine then never approves on the person's behalf.
pub(super) const ASK: &str = "ask";
pub(super) const ACCEPT_EDITS: &str = "accept_edits";
pub(super) const ALLOW_ALL: &str = "allow_all";

fn client_modes(current: Option<&str>) -> ConfigOption {
    let choice = |value: &str, name: &str, description: &str, kind: &str| ConfigChoice {
        value: value.into(),
        name: name.into(),
        description: Some(description.into()),
        kind: Some(kind.into()),
    };
    let options = vec![
        choice(ASK, "Ask every time", "Ask before every action", "standard"),
        choice(
            ACCEPT_EDITS,
            "Accept edits",
            "Approve file edits inside the pane directory",
            "standard",
        ),
        choice(
            ALLOW_ALL,
            "Allow all",
            "Approve every action",
            FULL_ACCESS_KIND,
        ),
    ];
    let current = current
        .filter(|value| options.iter().any(|choice| choice.value == *value))
        .unwrap_or(ASK);
    ConfigOption {
        id: PERMISSION_MODE_CATEGORY.into(),
        name: "Mode".into(),
        description: Some("Enforced by Soyeht: this agent announces no permission modes".into()),
        category: Some(PERMISSION_MODE_CATEGORY.into()),
        r#type: ConfigType::Select,
        current_value: ConfigValue::V0(current.into()),
        options,
    }
}

/// The mode the engine enforces, when the agent announces none of its own.
pub(super) fn engine_policy(state: &State) -> Option<&str> {
    let option = state.options.mode()?;
    (state.options.route(&option.id) == Some(&Route::Client))
        .then(|| state.options.current_mode())
        .flatten()
}

/// The announced option a `requested_options` key selects.
pub(crate) fn requested_option<'a>(options: &'a Options, key: &str) -> Option<&'a ConfigOption> {
    let category = if key == "effort" {
        "thought_level"
    } else {
        key
    };
    options
        .values
        .iter()
        .find(|option| option.category.as_deref() == Some(category) || option.id == category)
}

/// The `requested_options` key an announced option satisfies.
fn requested_key(option: &ConfigOption) -> &str {
    match option.category.as_deref().unwrap_or(&option.id) {
        "thought_level" => "effort",
        other => other,
    }
}

/// Asks a new session for the model and effort of the one it replaces. Only what it offers is
/// asked, for a refused option holds the queue, and a choice that already waits wins.
pub(super) fn keep_model_and_effort(state: &mut State, previous: &Options) {
    for key in ["model", "effort"] {
        let Some(wanted) = requested_option(previous, key).map(|old| &old.current_value) else {
            continue;
        };
        let offered = requested_option(&state.options, key)
            .is_some_and(|new| state.options.request("", &new.id, wanted).is_ok());
        if offered && !state.requested_options.contains_key(key) {
            state
                .requested_options
                .insert(key.to_owned(), wanted.clone());
        }
    }
}

/// Gives an agent that announces no modes the engine's own, starting in the
/// pane's mode when it is one of them.
fn ensure_engine_modes(state: &mut State) -> Result<()> {
    let mode = state.mode.clone();
    state
        .options
        .ensure_mode(|| client_modes(mode.as_deref()))
        .map_err(native_error)
}

/// Adopts the options a new or reloaded session announced. Agents without
/// native modes get the engine's modes; the pane's mode is queued for
/// re-application when the agent offers it but reports another one.
pub(super) fn open_session(state: &mut State, options: Options) -> Result<()> {
    state.options = options;
    // A failure belongs to the session that refused; a new one tries again.
    state.initial_config_failed = false;
    if let Some(ceiling) = &mut state.mode_ceiling {
        ceiling.reopened();
    }
    ensure_engine_modes(state)?;
    match state.mode.clone() {
        Some(mode)
            if engine_policy(state).is_none()
                && state.options.offers_mode(&mode)
                && state.options.current_mode() != Some(mode.as_str()) =>
        {
            state
                .requested_options
                .insert(MODE_KEY.into(), ConfigValue::V0(mode));
        }
        _ => keep_harness_mode(state),
    }
    Ok(())
}

/// The name the harness announced for one of its modes, else the identifier.
fn mode_name(state: &State, value: &str) -> String {
    state
        .options
        .mode()
        .and_then(|option| option.options.iter().find(|choice| choice.value == value))
        .map_or_else(|| value.to_owned(), |choice| choice.name.clone())
}

/// Stops applying the pane's mode: the mode the harness reports becomes the
/// pane's mode, so a mode the harness does not offer is never restored later.
pub(super) fn keep_harness_mode(state: &mut State) {
    state.requested_options.remove(MODE_KEY);
    state.mode = state.options.current_mode().map(str::to_owned);
}

/// The harness refused to enter the pane's mode. The queue continues in the
/// mode it reports, and the transcript says so.
pub(super) fn refused_mode(
    state: &mut State,
    generation: u32,
    refused: &ConfigValue,
    changes: &mut Changes,
) -> Result<()> {
    keep_harness_mode(state);
    let refused = match refused {
        ConfigValue::V0(value) => mode_name(state, value),
        ConfigValue::V1(value) => value.to_string(),
    };
    let kept = state
        .mode
        .as_deref()
        .map_or_else(|| "its own mode".into(), |value| mode_name(state, value));
    let notice = transcript::new_message(
        state,
        generation,
        TranscriptRole::System,
        TranscriptKind::System,
        format!("The agent did not enter {refused}; it stays in {kept}"),
        true,
    )?;
    changes.messages.push(notice);
    Ok(())
}

/// Why a pane stops when the agent that started it leaves it no mode to run in.
pub(crate) const MODE_CEILING_STOP: &str =
    "No permission mode of this agent stays within the mode of the agent that started it";

/// What the transcript says when the engine cancels a turn for the agent having raised its mode.
pub(crate) const MODE_CEILING_CANCELLED: &str = "Turn cancelled: the agent raised its permission mode above the mode of the agent that started this pane.";

/// Why the task of a pane goes back to the queue when the engine cancels its turn for that.
pub(crate) const MODE_CEILING_RETURNED: &str = "returned: mode_ceiling, the agent raised its permission mode above the mode of the agent that started its pane";

/// Keeps the pane within the mode of the agent that started it. A mode the pane would run above
/// it is replaced by the most permissive one within it, and the transcript says so. `false`
/// when the harness offers no mode within it, or refused the one asked for: the pane stops.
pub(crate) fn hold_mode_ceiling(
    state: &mut State,
    generation: u32,
    changes: &mut Changes,
) -> Result<bool> {
    let Some(mut ceiling) = state.mode_ceiling.take() else {
        return Ok(true);
    };
    // A queue that stopped on a failed option applies no mode.
    let wanted = match state.requested_options.get(MODE_KEY) {
        Some(ConfigValue::V0(mode)) if !state.initial_config_failed => Some(mode.clone()),
        _ => None,
    };
    let verdict = ceiling.verdict(state, wanted.as_deref());
    state.mode_ceiling = Some(ceiling);
    match verdict {
        Verdict::Within => {}
        Verdict::Stop => return Ok(false),
        Verdict::Switch(mode) => {
            let notice = transcript::new_message(
                state,
                generation,
                TranscriptRole::System,
                TranscriptKind::System,
                format!(
                    "The agent that started this one is in a lower permission mode; it starts in {}",
                    mode_name(state, &mode)
                ),
                true,
            )?;
            changes.messages.push(notice);
            state
                .requested_options
                .insert(MODE_KEY.into(), ConfigValue::V0(mode));
        }
    }
    Ok(true)
}

/// Records a confirmed option; a confirmed mode becomes the pane's mode.
pub(super) fn confirmed(state: &mut State, options: Options, config: &str) {
    state.options = options;
    if let Some(option) = state
        .options
        .values
        .iter()
        .find(|option| option.id == config)
    {
        let key = requested_key(option).to_owned();
        state.requested_options.remove(&key);
        if key == MODE_KEY {
            state.mode = state.options.current_mode().map(str::to_owned);
        }
    }
}

/// Applies an announcement the agent made on its own. A mode it chose itself
/// becomes the pane's mode unless the engine is still applying a mode; a
/// pending change of another option does not hide it.
pub(super) fn agent_changed(state: &mut State, options: Options) -> Result<()> {
    state.options = state.options.adopt(options).map_err(native_error)?;
    ensure_engine_modes(state)?;
    let applying_mode = state.operation.as_ref().is_some_and(|operation| {
        state
            .options
            .mode()
            .is_some_and(|option| option.id == operation.config_id)
    });
    if state.phase == super::state::Phase::Ready
        && !state.requested_options.contains_key(MODE_KEY)
        && !applying_mode
    {
        state.mode = state.options.current_mode().map(str::to_owned);
    }
    // A pane that carries a ceiling does not keep a mode above it because the agent moved
    // there on its own: the next advance checks it again.
    let exceeded = state.phase == super::state::Phase::Ready
        && !applying_mode
        && state
            .mode_ceiling
            .as_ref()
            .is_some_and(|ceiling| ceiling.exceeded_by(state));
    if exceeded && let Some(ceiling) = state.mode_ceiling.as_mut() {
        ceiling.reopened();
    }
    Ok(())
}

/// An agent that moved itself above the ceiling of its pane while a turn runs is stopped: the
/// turn is cancelled, so no further tool call runs in the higher mode, and the queue is held
/// until a person resumes it. The mode itself is put back by the check the move re-armed.
pub(super) fn hold_turn_above_ceiling(
    store: &impl crate::ports::StorePort,
    pane: &str,
    state: &mut State,
    saved: &mut crate::model::StoredPane,
    changes: &mut Changes,
    when: (i64, &str),
) -> Result<bool> {
    let above = state.phase == super::state::Phase::Ready
        && state.active.is_some()
        && state.cancel_at_ms.is_none()
        && state
            .mode_ceiling
            .as_ref()
            .is_some_and(|ceiling| ceiling.pending() && ceiling.exceeded_by(state));
    if above {
        super::methods::cancel(store, pane, state, saved, changes, when.0, when.1)?;
        state.cancelled_for_ceiling = true;
    }
    Ok(above)
}

pub struct ChangeRequest<'a> {
    pub config: &'a str,
    pub value: ConfigValue,
    pub user: Option<UserOperation>,
    pub started_at: String,
    pub now_ms: i64,
}

/// Applies a client-enforced option locally without a native request.
pub(super) fn apply_client_option(
    state: &mut State,
    config: &str,
    value: &ConfigValue,
) -> Result<()> {
    let options = state
        .options
        .confirmed(config, value, &json!({}))
        .map_err(native_error)?;
    confirmed(state, options, config);
    Ok(())
}

/// Starts a configuration change. Returns the pending operation, or `None`
/// when the engine enforces the option itself and applied it at once.
pub fn begin(
    state: &mut State,
    pane: &str,
    request: ChangeRequest<'_>,
    changes: &mut Changes,
) -> Result<Option<String>> {
    let ChangeRequest {
        config,
        value,
        user,
        started_at,
        now_ms,
    } = request;
    if state.operation.is_some() || state.cancel_at_ms.is_some() {
        return Err(errors::pane_busy("Another pane operation is pending"));
    }
    let session = state
        .session_id
        .as_deref()
        .filter(|_| state.phase == Phase::Ready)
        .ok_or_else(|| errors::pane_busy("Agent session is not ready"))?;
    let Some((method, params)) = state
        .options
        .request(session, config, &value)
        .map_err(native_error)?
    else {
        apply_client_option(state, config, &value)?;
        changes.events.push(pending(&PaneConfigChangedDraft {
            pane_id: pane.into(),
            config_id: config.into(),
            value,
            options: state.options.values.clone(),
            session_preserved: true,
        })?);
        return Ok(None);
    };
    let id = Uuid::new_v4().to_string();
    state.operation = Some(ConfigOperation {
        operation_id: id.clone(),
        config_id: config.into(),
        value: value.clone(),
        started_at,
    });
    state.operation_user = user;
    state.operation_timed_out = false;
    changes.events.push((
        event::PANE_CONFIG_CHANGING.into(),
        json!({"paneId":pane,"configId":config,"value":value,"operationId":id}),
    ));
    responses::call(
        state,
        changes,
        method,
        params,
        &Purpose::identified(&id),
        now_ms,
    )?;
    Ok(Some(id))
}

pub fn applied(value: &ConfigValue) -> serde_json::Value {
    json!({"applied":true,"effective":value,"sessionPreserved":true})
}

impl Core {
    /// Whether `mode` approves everything: the engine's own `allow_all`, a
    /// well-known full-access identifier, or a mode a running harness marks so.
    pub(crate) fn is_full_access_mode(&self, mode: &str) -> bool {
        mode == ALLOW_ALL
            || soyeht_acp::config::is_known_full_access_id(mode)
            || self.agents.marks_full_access(mode, FULL_ACCESS_KIND)
    }

    /// Whether the pane's agent is in a mode that approves everything now: the mode it runs
    /// in, or the one it was asked to start in while its modes are not announced yet.
    pub(crate) fn agent_in_full_access(&self, state: &State) -> bool {
        [state.options.current_mode(), state.mode.as_deref()]
            .into_iter()
            .flatten()
            .any(|mode| self.is_full_access_mode(mode))
    }

    /// Only a person may start work in a mode that approves everything; a
    /// chief agent writing tasks cannot grant it to itself or other agents.
    pub(crate) fn require_person_for_full_access<'a>(
        &self,
        role: &Role,
        modes: impl IntoIterator<Item = Option<&'a str>>,
    ) -> Result<()> {
        if role.is_person()
            || !modes
                .into_iter()
                .flatten()
                .any(|mode| self.is_full_access_mode(mode))
        {
            return Ok(());
        }
        Err(errors::forbidden_role(
            "Only a person can give a task full access",
        ))
    }

    /// Applies the options a pane was opened with, one native change at a
    /// time. A mode the agent does not offer is dropped: the agent keeps its
    /// own mode rather than a guessed one.
    pub fn configure_initial_agent(&mut self, pane: &str) -> Result<()> {
        let mut state = self.agent_state(pane)?;
        let ceiling_pending = state
            .mode_ceiling
            .as_ref()
            .is_some_and(ModeCeiling::pending);
        if state.operation.is_some() || (state.initial_config_failed && !ceiling_pending) {
            return Ok(());
        }
        let mut changes = Changes::default();
        let generation = self.pane(pane)?.stored.pane.generation;
        if !hold_mode_ceiling(&mut state, generation, &mut changes)? {
            return self.stop_agent_above_ceiling(pane, MODE_CEILING_STOP);
        }
        while !state.initial_config_failed
            && let Some((key, desired)) = state
                .requested_options
                .first_key_value()
                .map(|(k, v)| (k.clone(), v.clone()))
        {
            let offered = requested_option(&state.options, &key).filter(|_| {
                key != MODE_KEY
                    || matches!(&desired, ConfigValue::V0(mode) if state.options.offers_mode(mode))
            });
            let Some(option) = offered.cloned() else {
                if key == MODE_KEY {
                    keep_harness_mode(&mut state);
                    continue;
                }
                state.initial_config_failed = true;
                changes.events.push(config_failed(
                    pane,
                    key,
                    desired,
                    "Requested selector is not offered by this session",
                )?);
                break;
            };
            if option.current_value == desired {
                let options = state.options.clone();
                confirmed(&mut state, options, &option.id);
                continue;
            }
            match begin(
                &mut state,
                pane,
                ChangeRequest {
                    config: &option.id,
                    value: desired.clone(),
                    user: None,
                    started_at: self.timestamp(),
                    now_ms: self.now_ms(),
                },
                &mut changes,
            ) {
                Ok(Some(_)) => {
                    state.initial_option = Some(key);
                    break;
                }
                Ok(None) => {}
                Err(error) => {
                    changes.events.push(config_failed(
                        pane,
                        option.id.clone(),
                        desired.clone(),
                        &error.to_string(),
                    )?);
                    if key == MODE_KEY {
                        refused_mode(&mut state, generation, &desired, &mut changes)?;
                        continue;
                    }
                    state.initial_config_failed = true;
                    break;
                }
            }
        }
        self.commit_agent(
            self.pane(pane)?.stored.clone(),
            state,
            changes,
            None,
            json!({}),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod full_access_tests {
    use super::*;
    use crate::{agents::state::Phase, core::Core};
    use soyeht_protocol::{ErrorKind, Role};

    #[test]
    fn only_people_may_request_full_access_for_tasks() {
        let root =
            std::env::temp_dir().join(format!("soyeht-full-access-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let core = Core::open(&root).unwrap();
        for mode in ["bypassPermissions", "agent-full-access", "allow_all"] {
            assert!(
                core.require_person_for_full_access(&Role::Chief, [Some(mode)])
                    .is_err()
            );
            assert!(
                core.require_person_for_full_access(&Role::Agent, [None, Some(mode)])
                    .is_err()
            );
            assert!(
                core.require_person_for_full_access(&Role::HumanLocal, [Some(mode)])
                    .is_ok()
            );
            assert!(
                core.require_person_for_full_access(&Role::HumanDevice, [Some(mode)])
                    .is_ok()
            );
        }
        assert!(
            core.require_person_for_full_access(&Role::Chief, [Some("read-only"), None])
                .is_ok()
        );
        crate::test_paths::remove_after(core, root);
    }

    #[test]
    fn config_change_is_refused_unless_session_is_ready() {
        let change_in = |phase: Phase| {
            let mut state = crate::agents::state::tests::state();
            state.phase = phase;
            state.session_id = Some("session-1".into());
            state.options = Options::from_response(&json!({"configOptions": [{"id": "model",
                "name": "Model", "category": "model", "type": "select", "currentValue": "a",
                "options": [{"value": "a", "name": "A"}, {"value": "b", "name": "B"}]}]}))
            .unwrap();
            let request = ChangeRequest {
                config: "model",
                value: ConfigValue::V0("b".into()),
                user: None,
                started_at: "now".into(),
                now_ms: 1,
            };
            let mut changes = Changes::default();
            let answer = begin(&mut state, "agent", request, &mut changes);
            (answer, state.operation.is_some(), changes.outgoing.len())
        };
        for phase in [
            Phase::Initializing,
            Phase::ProbeNew,
            Phase::ProbeList,
            Phase::ProbeLoad,
            Phase::ProbeConfig,
            Phase::RestartAfterProbe,
            Phase::Opening,
            Phase::Loading,
            Phase::NeedsLogin,
            Phase::Recovering,
            Phase::Faulted,
        ] {
            let (answer, pending, sent) = change_in(phase.clone());
            let error = answer.unwrap_err();
            assert_eq!(errors::kind(&error), ErrorKind::PaneBusy, "{phase:?}");
            assert_eq!(error.to_string(), "Agent session is not ready", "{phase:?}");
            assert_eq!((pending, sent), (false, 0), "{phase:?}");
        }
        let (answer, pending, sent) = change_in(Phase::Ready);
        assert!(answer.unwrap().is_some());
        assert_eq!((pending, sent), (true, 1));
    }
}
