//! The messages for the harness of a terminal pane, from the moment `agent.message` accepts one.
//!
//! One queue per pane, in the order the engine accepted the messages, whoever sent them. A row is
//! written in the transaction that answers the sender, and it is what a restart finds.

use crate::database::{Change, Error, Result, Store};
use rusqlite::{Connection, Params, params};
use serde::{Serialize, de::DeserializeOwned};
use soyeht_protocol::{AgentMessageDelivery, AgentMessageReason, AgentMessageSource, limits};

/// How long a message waits, and how long its row is kept after it ended, so its sender can still
/// ask what became of it and a reply to it finds who wrote it.
const KEPT_MS: i64 = limits::TERMINAL_MESSAGE_TTL_SEC as i64 * 1_000;

/// The states a pane's bound counts, as SQL lists them.
const OPEN: &str = "('queued','typing','typed','handed','needs_you')";

/// The states a message can expire in.
const EXPIRES: &str = "('queued','needs_you','pasted')";

/// The states nothing but a late sign of the harness changes.
const FINAL: &str = "('delivered','unconfirmed','expired','dismissed','closed')";

/// Where a message is. Which state may follow which is for who types them to decide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalMessageState {
    /// Stored, and nothing of it was typed. One held for the person stays here.
    Queued,
    /// The engine recorded that it types it now; without a recorded outcome nobody knows how
    /// much of it the terminal took.
    Typing,
    /// Typed and submitted, not yet seen by the harness.
    Typed,
    /// Given to a hook of the harness at the end of a turn, with no sign yet that it went on.
    Handed,
    /// The harness told, or its record shows, that it took the message.
    Delivered,
    /// Typed and submitted, or pasted, in a harness that has nothing that can confirm it. For one
    /// the person started, a turn began after it and nothing proves with which text.
    Unconfirmed,
    /// The engine does not type it again, and the person has to look: the text may be in the
    /// input line.
    NeedsYou,
    /// The person pasted it. The harness can still tell that it took it.
    Pasted,
    /// It waited longer than a message may.
    Expired,
    /// The person dismissed it.
    Dismissed,
    /// The pane, or the process the message waited for, went away. For a harness the person
    /// started that process is the pane's shell: the message waits for a later run of the harness.
    Closed,
}

impl TerminalMessageState {
    const ALL: [Self; 11] = [
        Self::Queued,
        Self::Typing,
        Self::Typed,
        Self::Handed,
        Self::Delivered,
        Self::Unconfirmed,
        Self::NeedsYou,
        Self::Pasted,
        Self::Expired,
        Self::Dismissed,
        Self::Closed,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Typing => "typing",
            Self::Typed => "typed",
            Self::Handed => "handed",
            Self::Delivered => "delivered",
            Self::Unconfirmed => "unconfirmed",
            Self::NeedsYou => "needs_you",
            Self::Pasted => "pasted",
            Self::Expired => "expired",
            Self::Dismissed => "dismissed",
            Self::Closed => "closed",
        }
    }

    fn parse(text: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|state| state.as_str() == text)
            .ok_or(Error::InvalidTerminalMessage)
    }
}

/// A message as the engine accepted it.
#[derive(Clone, Debug, PartialEq)]
pub struct NewTerminalMessage {
    /// The prompt id the sender is answered with.
    pub id: String,
    /// The short id the header shows, without its `m:`; no other row has it.
    pub message_id: String,
    pub recipient: AgentMessageSource,
    /// The pane that sent it, or none for a note of the engine, which no bound counts.
    pub source: Option<AgentMessageSource>,
    /// The key of the sender's request: a sender has one message for a key.
    pub idempotency_key: Option<String>,
    /// The reduced text, with no header.
    pub text: String,
    pub accepted_ms: i64,
    /// What the sender was told of when it arrives.
    pub delivery: AgentMessageDelivery,
}

/// A stored message.
#[derive(Clone, Debug, PartialEq)]
pub struct TerminalMessage {
    pub accepted: NewTerminalMessage,
    pub state: TerminalMessageState,
    /// Why it is not further: at first what the sender was told.
    pub reason: Option<AgentMessageReason>,
    /// When it came to `state`.
    pub changed_ms: i64,
    /// How many times the engine began to type it.
    pub attempts: u32,
    /// The key of the terminal input of the last attempt.
    pub input_key: Option<String>,
}

/// The word of a value of an enum of the wire, and back.
fn word(value: &impl Serialize) -> Result<String> {
    match serde_json::to_value(value)? {
        serde_json::Value::String(word) => Ok(word),
        _ => Err(Error::InvalidTerminalMessage),
    }
}

fn from_word<T: DeserializeOwned>(word: String) -> Result<T> {
    Ok(serde_json::from_value(serde_json::Value::String(word))?)
}

/// Puts a message last in the queue of its recipient, with the `reason` its sender is told.
pub fn accept_in(
    change: &Change<'_>,
    message: &NewTerminalMessage,
    reason: Option<&AgentMessageReason>,
) -> Result<()> {
    let source = message.source.as_ref();
    change.connection().execute(
        "INSERT INTO terminal_messages(id,message_id,pane_id,recipient,source_pane_id,source,idempotency_key,text,accepted_ms,changed_ms,state,delivery,reason) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?9,?10,?11,?12)",
        params![
            message.id,
            message.message_id,
            message.recipient.pane_id,
            serde_json::to_string(&message.recipient)?,
            source.map(|source| &source.pane_id),
            source.map(serde_json::to_string).transpose()?,
            message.idempotency_key,
            message.text,
            message.accepted_ms,
            TerminalMessageState::Queued.as_str(),
            word(&message.delivery)?,
            reason.map(word).transpose()?,
        ],
    )?;
    Ok(())
}

/// What a new message to a pane finds there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenMessages {
    /// The open messages of the pane, from every sender.
    pub total: usize,
    /// Those of the one sender asked about.
    pub from_sender: usize,
    /// Whether one of them, or a note of the engine, is typed before a new one.
    pub ahead: bool,
}

/// The open messages of `pane` that will not expire by `since_ms`, how many `sender` sent, and
/// whether one is ahead of a new message to `harness`: any that is in flight, or one that waits for
/// the same harness.
pub fn open_of(
    store: &Store,
    pane: &str,
    sender: &str,
    since_ms: i64,
    harness: &str,
) -> Result<OpenMessages> {
    let (total, from_sender, ahead): (u32, u32, u32) = store
        .connection()
        .prepare_cached(
            "SELECT COUNT(source_pane_id), COALESCE(SUM(source_pane_id=?2),0), \
             COALESCE(SUM(state IN ('typing','typed','handed') OR \
             (state='queued' AND json_extract(recipient,'$.harness')=?4)),0) \
             FROM terminal_messages WHERE pane_id=?1 AND \
             (state IN ('typing','typed','handed') OR \
             (state IN ('queued','needs_you') AND accepted_ms>?3))",
        )?
        .query_row(params![pane, sender, since_ms, harness], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    Ok(OpenMessages {
        total: total as usize,
        from_sender: from_sender as usize,
        ahead: ahead > 0,
    })
}

/// Whether a stored message, of any pane and in any state, has this short id.
pub fn has_message_id(store: &Store, message_id: &str) -> Result<bool> {
    Ok(store
        .connection()
        .prepare_cached("SELECT 1 FROM terminal_messages WHERE message_id=?1")?
        .exists([message_id])?)
}

/// Reads one row from a full-column `terminal_messages` query.
fn decode_row(row: &rusqlite::Row<'_>) -> Result<TerminalMessage> {
    let source: Option<String> = row.get(3)?;
    Ok(TerminalMessage {
        accepted: NewTerminalMessage {
            id: row.get(0)?,
            message_id: row.get(1)?,
            recipient: serde_json::from_str(&row.get::<_, String>(2)?)?,
            source: source.as_deref().map(serde_json::from_str).transpose()?,
            idempotency_key: row.get(4)?,
            text: row.get(5)?,
            accepted_ms: row.get(6)?,
            delivery: from_word(row.get(7)?)?,
        },
        state: TerminalMessageState::parse(&row.get::<_, String>(8)?)?,
        reason: row
            .get::<_, Option<String>>(9)?
            .map(from_word)
            .transpose()?,
        changed_ms: row.get(10)?,
        attempts: row.get(11)?,
        input_key: row.get(12)?,
    })
}

/// Every message that `filter`, the end of a query, selects.
fn select(store: &Store, filter: &str, values: impl Params) -> Result<Vec<TerminalMessage>> {
    let mut statement = store.connection().prepare_cached(&format!(
        "SELECT id,message_id,recipient,source,idempotency_key,text,accepted_ms,delivery,state,\
         reason,changed_ms,attempts,input_key FROM terminal_messages WHERE {filter}"
    ))?;
    let mut rows = statement.query(values)?;
    let mut messages = Vec::new();
    while let Some(row) = rows.next()? {
        messages.push(decode_row(row)?);
    }
    Ok(messages)
}

/// The first message that `filter`, the end of a query, selects.
fn first(store: &Store, filter: &str, values: impl Params) -> Result<Option<TerminalMessage>> {
    Ok(select(store, &format!("{filter} LIMIT 1"), values)?
        .into_iter()
        .next())
}

/// The message with prompt id `id`, in any state.
pub fn by_id(store: &Store, id: &str) -> Result<Option<TerminalMessage>> {
    first(store, "id=?1", [id])
}

/// The message with short id `message_id`, of any pane and in any state.
pub fn by_message_id(store: &Store, message_id: &str) -> Result<Option<TerminalMessage>> {
    first(store, "message_id=?1", [message_id])
}

/// The message `pane` was sent under the short id `message_id`, in any state.
pub fn received(store: &Store, pane: &str, message_id: &str) -> Result<Option<TerminalMessage>> {
    first(store, "message_id=?1 AND pane_id=?2", [message_id, pane])
}

/// The message `pane` sent with the request `idempotency_key`, in any state.
pub fn sent(store: &Store, pane: &str, idempotency_key: &str) -> Result<Option<TerminalMessage>> {
    first(
        store,
        "source_pane_id=?1 AND idempotency_key=?2",
        [pane, idempotency_key],
    )
}

/// The message of `pane` to type next for each harness it was sent to: the one accepted first of
/// those still `queued`. A message for a harness that left holds up none for the next (R21).
pub fn queue_heads(store: &Store, pane: &str) -> Result<Vec<TerminalMessage>> {
    select(
        store,
        "seq IN (SELECT MIN(seq) FROM terminal_messages WHERE pane_id=?1 AND state='queued' \
         GROUP BY json_extract(recipient,'$.harness')) ORDER BY seq",
        [pane],
    )
}

/// Every `queued` message of `pane`, oldest first.
pub fn queued(store: &Store, pane: &str) -> Result<Vec<TerminalMessage>> {
    select(store, "pane_id=?1 AND state='queued' ORDER BY seq", [pane])
}

/// Whether any message of `pane` is currently `typing`.
pub fn has_typing(store: &Store, pane: &str) -> Result<bool> {
    Ok(store
        .connection()
        .prepare_cached(
            "SELECT 1 FROM terminal_messages WHERE pane_id=?1 AND state='typing' LIMIT 1",
        )?
        .exists([pane])?)
}

/// The oldest `pasted` message of `pane`.
pub fn oldest_pasted(store: &Store, pane: &str) -> Result<Option<TerminalMessage>> {
    first(store, "pane_id=?1 AND state='pasted' ORDER BY seq", [pane])
}

/// Every non-final message of every pane: open ones before `pasted`, each oldest first.
pub fn non_final(store: &Store) -> Result<Vec<TerminalMessage>> {
    select(
        store,
        &format!("state NOT IN {FINAL} ORDER BY CASE WHEN state='pasted' THEN 1 ELSE 0 END, seq"),
        [],
    )
}

/// Whether `pane` has any non-final message left.
pub fn has_non_final(store: &Store, pane: &str) -> Result<bool> {
    Ok(store
        .connection()
        .prepare_cached(&format!(
            "SELECT 1 FROM terminal_messages WHERE pane_id=?1 AND state NOT IN {FINAL} LIMIT 1"
        ))?
        .exists([pane])?)
}

/// Every message in `state` that came from a pane (not a note), as `(id, accepted_ms)`.
pub fn with_source(store: &Store, state: TerminalMessageState) -> Result<Vec<(String, i64)>> {
    let rows = store
        .connection()
        .prepare_cached(
            "SELECT id, accepted_ms FROM terminal_messages \
             WHERE state=?1 AND source_pane_id IS NOT NULL ORDER BY seq",
        )?
        .query_map([state.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Dismisses one message in `queued`, `pasted` or `needs_you`.
pub fn dismiss_one_in(change: &Change<'_>, id: &str, at_ms: i64) -> Result<bool> {
    let sql = format!(
        "UPDATE terminal_messages SET state='dismissed', changed_ms=?2 \
         WHERE id=?1 AND state IN {EXPIRES}"
    );
    Ok(change.connection().execute(&sql, params![id, at_ms])? > 0)
}

/// When the oldest message that can expire was accepted.
pub fn next_to_expire(store: &Store) -> Result<Option<i64>> {
    let sql = format!("SELECT MIN(accepted_ms) FROM terminal_messages WHERE state IN {EXPIRES}");
    Ok(store
        .connection()
        .prepare_cached(&sql)?
        .query_row([], |row| row.get(0))?)
}

/// Dismisses every message of `pane` from `source_pane` (none for the engine's own notes) in
/// `queued`, `pasted` or `needs_you`, oldest first, and answers their `(id, message_id)` pairs.
pub fn dismiss_sender_in(
    change: &Change<'_>,
    pane: &str,
    source_pane: Option<&str>,
    at_ms: i64,
) -> Result<Vec<(String, String)>> {
    let conn = change.connection();
    let filter = format!("pane_id=?1 AND source_pane_id IS ?2 AND state IN {EXPIRES}");
    let ids = conn
        .prepare_cached(&format!(
            "SELECT id, message_id FROM terminal_messages WHERE {filter} ORDER BY seq"
        ))?
        .query_map(params![pane, source_pane], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    if !ids.is_empty() {
        let sql =
            format!("UPDATE terminal_messages SET state='dismissed', changed_ms=?3 WHERE {filter}");
        conn.execute(&sql, params![pane, source_pane, at_ms])?;
    }
    Ok(ids)
}

/// A step of a message from one state to another.
#[derive(Clone, Debug)]
pub struct StateChange<'a> {
    pub from: TerminalMessageState,
    pub to: TerminalMessageState,
    pub at_ms: i64,
    /// Why it is not further, or none when there is nothing to say.
    pub reason: Option<AgentMessageReason>,
    /// The key of the terminal input the engine begins to type it with: it is kept, and the
    /// attempt is counted.
    pub input_key: Option<&'a str>,
}

/// Makes `step` with the message `id`, and says whether the message was in the state it starts
/// from: one that moved on meanwhile is left as it is.
pub fn set_state_in(change: &Change<'_>, id: &str, step: &StateChange<'_>) -> Result<bool> {
    let changed = change.connection().execute(
        "UPDATE terminal_messages SET state=?3, changed_ms=?4, reason=COALESCE(?5,reason), \
         attempts=attempts+(?6 IS NOT NULL), input_key=COALESCE(?6,input_key) \
         WHERE id=?1 AND state=?2",
        params![
            id,
            step.from.as_str(),
            step.to.as_str(),
            step.at_ms,
            step.reason.as_ref().map(word).transpose()?,
            step.input_key,
        ],
    )?;
    Ok(changed > 0)
}

/// Reconciles messages left in flight when the engine stopped: a message that was being typed may
/// have left text in the input line (`needs_you`), and one already typed or handed to a hook can
/// no longer be confirmed (`unconfirmed`). Answers the prompt ids of those that became `needs_you`.
pub fn recover_on_restart_in(change: &Change<'_>, now_ms: i64) -> Result<Vec<String>> {
    let conn = change.connection();
    let needs_you = conn
        .prepare_cached("SELECT id FROM terminal_messages WHERE state='typing' ORDER BY seq")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    for (to, from) in [
        ("needs_you", "'typing'"),
        ("unconfirmed", "'typed','handed'"),
    ] {
        let sql = format!(
            "UPDATE terminal_messages SET state='{to}', changed_ms=?1 WHERE state IN ({from})"
        );
        conn.execute(&sql, [now_ms])?;
    }
    Ok(needs_you)
}

/// The panes with a message that has not ended, and whether one of them is `queued`.
pub fn open_panes(store: &Store) -> Result<Vec<(String, bool)>> {
    let panes = store
        .connection()
        .prepare_cached(&format!(
            "SELECT pane_id, MAX(state='queued') FROM terminal_messages \
             WHERE state NOT IN {FINAL} GROUP BY pane_id"
        ))?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(panes)
}

/// Ends every non-final message of `pane` as `closed` when the pane closes or its process ends,
/// and answers their prompt ids, oldest first.
pub fn close_pane_in(change: &Change<'_>, pane: &str, now_ms: i64) -> Result<Vec<String>> {
    let conn = change.connection();
    let filter = format!("pane_id=?1 AND state NOT IN {FINAL}");
    let select_sql = format!("SELECT id FROM terminal_messages WHERE {filter} ORDER BY seq");
    let ids = conn
        .prepare_cached(&select_sql)?
        .query_map([pane], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    if !ids.is_empty() {
        let sql =
            format!("UPDATE terminal_messages SET state='closed', changed_ms=?2 WHERE {filter}");
        conn.execute(&sql, params![pane, now_ms])?;
    }
    Ok(ids)
}

/// Gives up, at `now_ms`, on every message of any pane that can expire and was accepted at
/// `through_ms` or before, and answers their ids, oldest first.
pub fn expire_in(change: &Change<'_>, through_ms: i64, now_ms: i64) -> Result<Vec<String>> {
    let conn = change.connection();
    let filter = format!("state IN {EXPIRES} AND accepted_ms<=?1");
    let select_sql = format!("SELECT id FROM terminal_messages WHERE {filter} ORDER BY seq");
    let expired = conn
        .prepare_cached(&select_sql)?
        .query_map([through_ms], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    if !expired.is_empty() {
        let sql =
            format!("UPDATE terminal_messages SET state='expired', changed_ms=?2 WHERE {filter}");
        conn.execute(&sql, [through_ms, now_ms])?;
    }
    Ok(expired)
}

/// Keeps at most `max_open` open engine notes on `pane` after one more is added by expiring the
/// oldest `queued` notes. Says which expired and whether room exists without dropping an in-flight
/// or `needs_you` note.
pub fn trim_notes_in(
    change: &Change<'_>,
    pane: &str,
    max_open: usize,
    now_ms: i64,
) -> Result<(Vec<String>, bool)> {
    let conn = change.connection();
    let open: u32 = conn
        .prepare_cached(&format!(
            "SELECT COUNT(*) FROM terminal_messages \
             WHERE pane_id=?1 AND source_pane_id IS NULL AND state IN {OPEN}"
        ))?
        .query_row([pane], |row| row.get(0))?;
    let need = (open as usize).saturating_add(1).saturating_sub(max_open);
    if need == 0 {
        return Ok((Vec::new(), true));
    }
    let ids = conn
        .prepare_cached(
            "SELECT id FROM terminal_messages \
             WHERE pane_id=?1 AND source_pane_id IS NULL AND state='queued' \
             ORDER BY seq LIMIT ?2",
        )?
        .query_map(params![pane, need as i64], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    if ids.len() < need {
        return Ok((Vec::new(), false));
    }
    let mut expire = conn.prepare_cached(
        "UPDATE terminal_messages SET state='expired', changed_ms=?2 WHERE id=?1",
    )?;
    for id in &ids {
        expire.execute(params![id, now_ms])?;
    }
    Ok((ids, true))
}

/// Removes the messages that ended so long ago that nobody asks for them. One that only waited is
/// the engine's to expire, which tells the apps and the sender ([`expire_in`]).
pub(crate) fn prune(connection: &Connection, now_ms: i64) -> Result<()> {
    let through_ms = now_ms.saturating_sub(KEPT_MS);
    connection.execute(
        &format!("DELETE FROM terminal_messages WHERE state IN {FINAL} AND changed_ms<?1"),
        [through_ms],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use TerminalMessageState as State;
    use serde_json::json;
    use soyeht_protocol::AgentMessageKind;

    fn store() -> (Store, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("sn-inbox-{}", uuid::Uuid::new_v4()));
        (Store::open(&path).unwrap(), path)
    }

    fn pane(id: &str) -> AgentMessageSource {
        AgentMessageSource {
            pane_id: id.into(),
            name: id.into(),
            harness: "Test".into(),
            kind: Some(AgentMessageKind::Agent),
            workspace_name: None,
        }
    }

    fn message(id: &str, recipient: &str, sender: &str, accepted_ms: i64) -> NewTerminalMessage {
        NewTerminalMessage {
            id: id.into(),
            message_id: id.to_ascii_uppercase(),
            recipient: pane(recipient),
            source: Some(pane(sender)),
            idempotency_key: Some(format!("key of {id}")),
            text: format!("text of {id}"),
            accepted_ms,
            delivery: AgentMessageDelivery::Waiting,
        }
    }

    fn change<T>(store: &mut Store, write: impl FnOnce(&Change<'_>) -> Result<T>) -> Result<T> {
        let mut answer = None;
        store.mutate("test", &uuid::Uuid::new_v4().to_string(), "x", |change| {
            answer = Some(write(change)?);
            Ok((json!({}), vec![]))
        })?;
        Ok(answer.unwrap())
    }

    fn accept(store: &mut Store, messages: &[NewTerminalMessage]) {
        let busy = Some(&AgentMessageReason::Busy);
        change(store, |tx| {
            messages.iter().try_for_each(|m| accept_in(tx, m, busy))
        })
        .unwrap();
    }

    /// Takes the message `id` from `from` to `to` at the moment 1.
    fn step(store: &mut Store, id: &str, from: State, to: State, key: Option<&str>) -> bool {
        let step = StateChange {
            from,
            to,
            at_ms: 1,
            reason: None,
            input_key: key,
        };
        change(store, |change| set_state_in(change, id, &step)).unwrap()
    }

    fn next(store: &Store, pane: &str) -> Option<String> {
        let first = queue_heads(store, pane).unwrap().into_iter().next();
        first.map(|m| m.accepted.id)
    }

    fn remove(store: Store, path: std::path::PathBuf) {
        drop(store);
        std::fs::remove_dir_all(path).unwrap();
    }

    fn open(store: &Store, sender: &str, since_ms: i64) -> (usize, usize, bool) {
        let open = open_of(store, "shell", sender, since_ms, "Test").unwrap();
        (open.total, open.from_sender, open.ahead)
    }

    #[test]
    fn the_queue_of_a_pane_is_in_the_order_of_acceptance_whoever_sent_and_survives_a_restart() {
        let (mut store, path) = store();
        // The clock went back between the first two: the order is that of acceptance.
        let sent_messages = [
            message("b", "shell", "plans", 500),
            message("a", "shell", "reviews", 400),
            message("other", "elsewhere", "plans", 450),
            message("c", "shell", "plans", 600),
        ];
        accept(&mut store, &sent_messages);
        drop(store);

        let mut store = Store::open(&path).unwrap();
        assert_eq!(open(&store, "plans", 0), (3, 2, true));
        assert_eq!(queued(&store, "shell").unwrap().len(), 3);
        let first = TerminalMessage {
            accepted: sent_messages[0].clone(),
            state: State::Queued,
            reason: Some(AgentMessageReason::Busy),
            changed_ms: 500,
            attempts: 0,
            input_key: None,
        };
        assert_eq!(queue_heads(&store, "shell").unwrap().remove(0), first);
        // The sender's request finds it too, and nobody else's does.
        assert_eq!(sent(&store, "plans", "key of b").unwrap().unwrap(), first);
        assert_eq!(sent(&store, "reviews", "key of b").unwrap(), None);
        // One moves on and the next is the oldest.
        assert!(step(&mut store, "b", State::Queued, State::Typed, None));
        assert_eq!(next(&store, "shell").as_deref(), Some("a"));
        assert_eq!(next(&store, "nobody"), None);
        remove(store, path);
    }

    #[test]
    fn a_short_id_and_a_senders_key_are_of_one_message_and_a_note_has_neither_sender_nor_key() {
        let (mut store, path) = store();
        accept(&mut store, &[message("a", "shell", "plans", 1)]);
        let mut same_id = message("b", "elsewhere", "reviews", 2);
        same_id.message_id = "A".into();
        let mut same_key = message("c", "elsewhere", "plans", 2);
        same_key.idempotency_key = Some("key of a".into());
        for refused in [same_id, same_key] {
            assert!(change(&mut store, |change| accept_in(change, &refused, None)).is_err());
        }
        assert!(has_message_id(&store, "A").unwrap());
        assert!(!has_message_id(&store, "B").unwrap());

        // Two notes of the engine: they count for no bound, and a new message is behind them.
        step(&mut store, "a", State::Queued, State::NeedsYou, None);
        assert_eq!(open(&store, "plans", 0), (1, 1, false));
        for id in ["n1", "n2"] {
            let mut note = message(id, "shell", "plans", 3);
            (note.source, note.idempotency_key) = (None, None);
            accept(&mut store, &[note]);
        }
        assert_eq!(open(&store, "plans", 0), (1, 1, true));
        remove(store, path);
    }

    #[test]
    fn only_an_open_message_counts_and_only_while_it_is_young_but_any_row_names_its_sender() {
        let (mut store, path) = store();
        for (at, state) in State::ALL.into_iter().enumerate() {
            let id = state.as_str();
            accept(&mut store, &[message(id, "shell", id, at as i64 + 1)]);
            step(&mut store, id, State::Queued, state, None);
            let found = received(&store, "shell", &id.to_ascii_uppercase())
                .unwrap()
                .unwrap();
            assert_eq!(found.state, state);
            assert_eq!(found.accepted.source.unwrap().pane_id, id);
        }
        assert_eq!(received(&store, "elsewhere", "QUEUED").unwrap(), None);
        assert!(State::parse("lost").is_err());
        // Each word the statements list is a state, and only a pasted one is neither open nor final.
        let listed = |list: &str| -> Vec<&'static str> {
            let words = list.trim_matches(['(', ')']).split(',');
            words
                .map(|word| State::parse(word.trim_matches('\'')).unwrap().as_str())
                .collect()
        };
        assert_eq!(listed(EXPIRES), ["queued", "needs_you", "pasted"]);
        let (open_words, final_words) = (listed(OPEN), listed(FINAL));
        for state in State::ALL {
            let lists = [&open_words, &final_words].map(|list| list.contains(&state.as_str()));
            let expected = usize::from(state != State::Pasted);
            assert_eq!(lists.into_iter().filter(|held| *held).count(), expected);
        }
        // Queued, typing, typed, handed and needs_you, accepted at 1 to 4 and 7. In-flight
        // messages do not expire and remain counted past `since_ms`.
        assert_eq!(open(&store, "typed", 0), (5, 1, true));
        assert_eq!(open(&store, "typed", 4), (4, 1, true));
        // Those that ended keep what they are, and the rest expire once.
        let expired = change(&mut store, |change| expire_in(change, 100, 100)).unwrap();
        assert_eq!(expired, ["queued", "needs_you", "pasted"]);
        assert_eq!(next_to_expire(&store).unwrap(), None);
        assert_eq!(open(&store, "typed", 0), (3, 1, true));
        let needs_you = change(&mut store, |tx| recover_on_restart_in(tx, 200)).unwrap();
        assert_eq!(needs_you, ["typing"]);
        for id in ["typed", "handed"] {
            let row = by_id(&store, id).unwrap().unwrap();
            assert_eq!((row.state, row.changed_ms), (State::Unconfirmed, 200));
        }
        assert_eq!(open(&store, "typed", 0), (1, 0, false));
        remove(store, path);
    }

    #[test]
    fn a_state_moves_only_from_the_one_expected_and_an_attempt_is_counted_with_its_key() {
        let (mut store, path) = store();
        accept(&mut store, &[message("a", "shell", "plans", 5)]);
        let typing = (State::Queued, State::Typing);
        assert!(step(&mut store, "a", typing.0, typing.1, Some("input-1")));
        assert!(!step(&mut store, "a", typing.0, typing.1, Some("input-2")));
        // Nothing was typed after all: it waits again, with its attempt and key on record.
        assert!(step(&mut store, "a", State::Typing, State::Queued, None));
        let waiting = queue_heads(&store, "shell").unwrap().remove(0);
        assert_eq!(waiting.attempts, 1);
        assert_eq!(waiting.input_key.as_deref(), Some("input-1"));
        assert_eq!(waiting.changed_ms, 1);
        assert_eq!(waiting.reason, Some(AgentMessageReason::Busy));
        remove(store, path);
    }

    #[test]
    fn a_message_that_waited_its_time_expires_and_its_row_is_kept_as_long_again() {
        let (mut store, path) = store();
        let now = chrono::Utc::now().timestamp_millis();
        accept(
            &mut store,
            &[
                message("old", "shell", "plans", now - 3 * KEPT_MS),
                message("limit", "elsewhere", "plans", now - KEPT_MS),
                message("young", "shell", "plans", now - KEPT_MS + 60_000),
            ],
        );
        // One that waited is not removed at once, however old: it ends now.
        store.prune().unwrap();
        assert_eq!(next_to_expire(&store).unwrap(), Some(now - 3 * KEPT_MS));
        let through = now - KEPT_MS;
        let expired = change(&mut store, |change| expire_in(change, through, now)).unwrap();
        assert_eq!(expired, ["old", "limit"]);
        assert_eq!(next_to_expire(&store).unwrap(), Some(through + 60_000));
        store.prune().unwrap();
        for (pane, id) in [("shell", "OLD"), ("elsewhere", "LIMIT")] {
            let ended = received(&store, pane, id).unwrap().unwrap();
            assert_eq!(ended.state, State::Expired);
            assert!(ended.changed_ms >= now);
        }
        assert_eq!(next(&store, "shell").as_deref(), Some("young"));

        // Ended at the moment 1, long ago.
        step(&mut store, "young", State::Queued, State::Delivered, None);
        store.prune().unwrap();
        assert!(!has_message_id(&store, "YOUNG").unwrap());
        assert!(has_message_id(&store, "LIMIT").unwrap());
        remove(store, path);
    }

    #[test]
    fn a_database_of_version_42_gains_the_table_and_opening_it_again_changes_nothing() {
        let (store, path) = store();
        drop(store);
        rusqlite::Connection::open(path.join("soyeht.db"))
            .unwrap()
            .execute_batch("DROP TABLE terminal_messages; PRAGMA user_version = 42;")
            .unwrap();
        let mut store = Store::open(&path).unwrap();
        accept(&mut store, &[message("a", "shell", "plans", 1)]);
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(next(&store, "shell").as_deref(), Some("a"));
        remove(store, path);
    }
}
