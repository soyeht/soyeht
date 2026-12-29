use crate::{
    agents::sender_line::PeerProcess,
    errors::{self, Result},
    outbox::Outbox,
    ports::StorePort,
    screen::Screen,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use soyeht_protocol::{
    Actor, AgentMessageSource, AgentSession, AttentionItem, ConfigValue, Pane, PaneClosedDraft,
    PaneConfigFailedDraft, PaneCreatedDraft, PaneExperimentCapture, PaneMode,
    PanePermissionAnswerResult, PanePermissionAnsweredDraft, PaneQueuedDraft, PaneState,
    PaneTurnEndedDraft, PaneUpdatedDraft, StateSource, TurnStopReason, Workspace,
    attachment::AttachmentAssembler, event, frame::Frame,
};
use std::collections::BTreeMap;

pub use soyeht_store::domain::PaneRecord as StoredPane;
pub struct RunningPane {
    pub stored: StoredPane,
    pub screen: Screen,
}

/// A request answered later: the connection and id that asked, and the method whose result
/// it will get.
pub struct Waiter {
    pub connection: String,
    pub request_id: Value,
    pub method: String,
}

pub struct Subscription {
    pub binary_ref: u32,
    pub stream_id: String,
    pub generation: u32,
    pub next: u64,
    pub replay_until: u64,
    pub replaying: bool,
    pub prelude: Option<Vec<u8>>,
    pub current: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.current
            .store(false, std::sync::atomic::Ordering::Release);
    }
}

pub struct Connected {
    pub outbox: Outbox,
    pub actor: Option<Actor>,
    pub scope: String,
    pub local: bool,
    /// Where a connection from the network came from, as the listener saw it; `None` for the
    /// local endpoint (ADR 0164).
    pub peer: Option<crate::pairing_peers::Peer>,
    pub signed_ui: bool,
    pub nonce: [u8; 32],
    pub events: bool,
    pub streams: BTreeMap<String, Subscription>,
    /// The subscriptions whose replay is still to be sent, and the read one waits for.
    pub replays: crate::replay::Replays,
    pub next_binary_ref: u32,
    pub pair_request: Option<String>,
    pub web_host: bool,
    /// Where this web host was told to take a pane and has not reported yet, by pane id: the
    /// commands that follow are for that site.
    pub web_destinations: BTreeMap<String, WebDestination>,
    pub attachments: AttachmentAssembler,
    /// The process (instance key and generation) of the terminal pane whose binding this
    /// connection presented. The connection speaks for that process only: once the pane runs
    /// another one, its requests are refused (ADR 0165).
    pub terminal_instance: Option<TerminalInstance>,
    /// The process that opened the connection, where the system names it.
    pub process: PeerProcess,
}

/// An address a pane was sent to, and the navigation it was on then.
pub struct WebDestination {
    pub url: String,
    pub generation: u32,
}

/// The process of a terminal pane, as the store knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalInstance {
    pub pane_id: String,
    pub instance_key: String,
    pub generation: u32,
}

/// With `contract-checks`, an event or a result the contract does not describe is an
/// internal error and one line in the log. Without it nothing is checked.
#[cfg(feature = "contract-checks")]
fn conforms(
    subject: &str,
    mismatch: std::result::Result<(), soyeht_protocol::contract::Mismatch>,
) -> Result<()> {
    mismatch.map_err(|mismatch| {
        let reason = mismatch.to_string();
        soyeht_platform::log::event(
            "engine.contract_mismatch",
            &[("subject", subject), ("reason", &reason)],
        );
        errors::internal(format!("Contract mismatch: {reason}"))
    })
}

/// Checks the parameters of the event `method` (see [`conforms`]).
#[cfg(feature = "contract-checks")]
pub fn check_event(method: &str, params: &Value) -> Result<()> {
    conforms("event", soyeht_protocol::contract::event(method, params))
}

#[cfg(not(feature = "contract-checks"))]
pub fn check_event(_method: &str, _params: &Value) -> Result<()> {
    Ok(())
}

/// Checks the result of the method `method` (see [`conforms`]).
#[cfg(feature = "contract-checks")]
pub fn check_result(method: &str, result: &Value) -> Result<()> {
    conforms("result", soyeht_protocol::contract::result(method, result))
}

#[cfg(not(feature = "contract-checks"))]
pub fn check_result(_method: &str, _result: &Value) -> Result<()> {
    Ok(())
}

/// An event built from its generated type, as the store takes it (it adds the event id, the
/// time and the actor).
pub fn pending<P: soyeht_protocol::EventParams>(params: &P) -> Result<(String, Value)> {
    params
        .to_event()
        .map_err(|_| errors::internal("Event serialization failed"))
}

/// The parameters of a request as the generated `...Params` type of its method. The edge has
/// validated them against the schema, so a failure here is a mismatch between that schema and the
/// type, not bad input from a client.
pub fn typed_params<T: DeserializeOwned>(params: &Value) -> Result<T> {
    serde_json::from_value(params.clone()).map_err(|error| errors::invalid(error.to_string()))
}

/// A result or an event body from its generated type.
pub fn to_value(value: &impl Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|_| errors::internal("Serialization failed"))
}

/// The generation of a pane's first process.
pub(crate) const FIRST_GENERATION: u32 = 1;

/// A pane the engine creates: idle and in the protocol's own words, with a fresh id, a first
/// generation, no size, no recording, the experiment capture off and no optional field set. A
/// site sets what differs with `..new_pane(..)` or the setters of `PaneSetup`.
pub(crate) fn new_pane(
    mode: PaneMode,
    workspace_id: impl Into<String>,
    name: impl Into<String>,
    cwd: impl Into<String>,
) -> Pane {
    Pane {
        pane_id: uuid::Uuid::new_v4().to_string(),
        workspace_id: workspace_id.into(),
        name: name.into(),
        cwd: cwd.into(),
        mode,
        state: PaneState::Idle,
        source: StateSource::Protocol,
        confidence: 1.0,
        phrase: "Ready".into(),
        generation: FIRST_GENERATION,
        cols: 0,
        rows: 0,
        record: false,
        experiment_capture: Some(PaneExperimentCapture {
            on: false,
            failure: None,
        }),
        pid: None,
        exit_code: None,
        stream_id: None,
        agent: None,
        url: None,
        title: None,
        viewport: None,
        incognito: None,
        project_path: None,
        web_session: None,
        writing_kind: None,
        writing_section: None,
        terminal_harness: None,
        terminal_messages: None,
        r#move: None,
        arrival: None,
        sized_by: None,
    }
}

/// A pane as it is stored when it is made: open, with a key of its own and no process yet.
pub(crate) fn stored_pane(pane: Pane) -> StoredPane {
    StoredPane {
        pane,
        closed: false,
        instance_key: uuid::Uuid::new_v4().to_string(),
        instance_id: None,
        supervisor_id: None,
        sequence_base: 0,
    }
}

/// What several kinds of pane are set up with after `new_pane`.
pub(crate) trait PaneSetup: Sized {
    /// The pane id, when the caller already holds it.
    fn with_id(self, pane_id: impl Into<String>) -> Self;
    /// A pane whose process is starting, with the phrase it shows meanwhile.
    fn starting(self, phrase: impl Into<String>) -> Self;
    /// A recorded agent pane of `cols` by `rows` cells running `agent`.
    fn recorded_agent(self, agent: AgentSession, cols: u32, rows: u32) -> Self;
}

impl PaneSetup for Pane {
    fn with_id(self, pane_id: impl Into<String>) -> Self {
        Self {
            pane_id: pane_id.into(),
            ..self
        }
    }

    fn starting(self, phrase: impl Into<String>) -> Self {
        Self {
            state: PaneState::Starting,
            phrase: phrase.into(),
            ..self
        }
    }

    fn recorded_agent(self, agent: AgentSession, cols: u32, rows: u32) -> Self {
        Self {
            record: true,
            cols,
            rows,
            agent: Some(agent),
            ..self
        }
    }
}

/// The time `ms` of the engine's clock as the protocol writes one (RFC 3339, in milliseconds).
pub(crate) fn timestamp_of(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(|| "1970-01-01T00:00:00.000Z".into())
}

/// `pane.created` for a pane that has no document yet.
pub fn pane_created(pane: &Pane) -> Result<(String, Value)> {
    pending(&PaneCreatedDraft {
        pane: pane.clone(),
        file: None,
        writing_document: None,
    })
}

/// `attention.changed`: the attention list of a workspace after a change added or removed an item.
pub fn attention_changed(workspace: &str, items: &[AttentionItem]) -> (String, Value) {
    (
        event::ATTENTION_CHANGED.into(),
        json!({"workspaceId":workspace,"count":items.len(),"items":items}),
    )
}

/// `pane.queued`: `n` prompts wait in the pane, `prompt_ids`. For a message another pane sent it
/// also names the sender and the recipient's own name, so a client can show the message flowing
/// between the two panes (ADR 0188). `agents::methods::queued` builds it from an agent's state.
pub fn pane_queued_from(
    pane_id: &str,
    n: usize,
    prompt_ids: Vec<String>,
    draft: bool,
    sender: Option<(AgentMessageSource, String)>,
) -> Result<(String, Value)> {
    let (agent_message, pane_name) = sender.unzip();
    pending(&PaneQueuedDraft {
        pane_id: pane_id.into(),
        n: u32::try_from(n).map_err(|_| errors::internal("Queue length overflow"))?,
        prompt_ids,
        draft,
        agent_message,
        pane_name,
    })
}

/// `pane.permission_answered`: the answer to a permission request of `pane_id`.
pub fn permission_answered(
    pane_id: &str,
    answer: &PanePermissionAnswerResult,
) -> Result<(String, Value)> {
    pending(&PanePermissionAnsweredDraft {
        pane_id: pane_id.into(),
        request_id: answer.request_id.clone(),
        result: answer.result.clone(),
        option_id: answer.option_id.clone(),
        by: answer.by.clone(),
    })
}

/// `pane.turn_ended`: the turn of `prompt_id` ended for `stop_reason`.
pub fn turn_ended(
    pane_id: &str,
    prompt_id: String,
    stop_reason: TurnStopReason,
) -> Result<(String, Value)> {
    pending(&PaneTurnEndedDraft {
        pane_id: pane_id.into(),
        prompt_id,
        stop_reason,
    })
}

/// `pane.config_failed`: the selector `config_id` did not take `value`.
pub fn config_failed(
    pane_id: &str,
    config_id: String,
    value: ConfigValue,
    reason: &str,
) -> Result<(String, Value)> {
    pending(&PaneConfigFailedDraft {
        pane_id: pane_id.into(),
        config_id,
        value,
        reason: reason.into(),
    })
}

pub fn pane_updated(pane: &Pane) -> Result<(String, Value)> {
    pending(&PaneUpdatedDraft { pane: pane.clone() })
}

pub fn pane_closed(pane_id: &str, workspace_id: &str) -> Result<(String, Value)> {
    pending(&PaneClosedDraft {
        pane_id: pane_id.into(),
        workspace_id: workspace_id.into(),
    })
}

pub fn notification(method: &str, params: Value) -> Result<Frame> {
    check_event(method, &params)?;
    Ok(Frame::Json(errors::json_bytes(
        &json!({"jsonrpc":"2.0","method":method,"params":params}),
    )?))
}
pub fn response(method: &str, id: Value, result: Value) -> Result<Frame> {
    check_result(method, &result)?;
    Ok(Frame::Json(errors::json_bytes(
        &json!({"jsonrpc":"2.0","id":id,"result":result}),
    )?))
}
pub fn request(id: Value, method: &str, params: Value) -> Result<Frame> {
    Ok(Frame::Json(errors::json_bytes(
        &json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
    )?))
}
pub fn failure(id: Value, error: soyeht_protocol::RpcError) -> Result<Frame> {
    Ok(Frame::Json(errors::json_bytes(
        &json!({"jsonrpc":"2.0","id":id,"error":error}),
    )?))
}

pub fn workspace(store: &impl StorePort, id: &str) -> Result<Workspace> {
    store
        .workspace(id)
        .map_err(errors::storage)?
        .ok_or_else(|| errors::not_found("Workspace not found"))
}

pub fn panes(store: &impl StorePort) -> Result<Vec<StoredPane>> {
    store.panes().map_err(errors::storage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attention_changed_counts_the_items_of_the_workspace() {
        let item = AttentionItem {
            attention_id: "task:WS-1:blocking".into(),
            pane_id: "pane-1".into(),
            request_id: None,
            message: "Needs input".into(),
            created_at: "2026-09-11T00:00:00Z".into(),
        };
        assert_eq!(
            attention_changed("workspace-1", &[item]),
            (
                "attention.changed".into(),
                json!({"workspaceId":"workspace-1","count":1,"items":[{
                    "attentionId":"task:WS-1:blocking","paneId":"pane-1",
                    "message":"Needs input","createdAt":"2026-09-11T00:00:00Z"}]})
            )
        );
    }

    fn turn_ended_event() -> Value {
        json!({
            "eventId": "1", "at": "2026-01-01T00:00:00Z",
            "paneId": "pane-1", "promptId": "prompt-1", "stopReason": "error"
        })
    }

    #[cfg(feature = "contract-checks")]
    #[test]
    fn an_event_or_result_the_contract_does_not_describe_is_an_error() {
        assert!(notification("pane.turn_ended", turn_ended_event()).is_ok());
        let mut misspelt = turn_ended_event();
        misspelt["paneID"] = misspelt["paneId"].take();
        assert!(notification("pane.turn_ended", misspelt).is_err());
        assert!(notification("pane.invented", json!({})).is_err());
        assert!(response("pane.close", json!(1), json!({"paneId": "pane-1"})).is_ok());
        assert!(response("pane.close", json!(1), json!({"pane": "pane-1"})).is_err());
    }

    #[cfg(not(feature = "contract-checks"))]
    #[test]
    fn without_the_checks_nothing_is_validated() {
        let mut misspelt = turn_ended_event();
        misspelt["paneID"] = misspelt["paneId"].take();
        assert!(notification("pane.turn_ended", misspelt).is_ok());
        assert!(response("pane.close", json!(1), json!({})).is_ok());
    }

    #[test]
    fn a_typed_event_carries_the_name_and_leaves_out_what_the_store_assigns() {
        let (name, params) =
            turn_ended("pane-1", "prompt-1".into(), TurnStopReason::Error).expect("typed event");
        assert_eq!(name, "pane.turn_ended");
        assert_eq!(
            params,
            json!({"paneId": "pane-1", "promptId": "prompt-1", "stopReason": "error"})
        );
    }
}
