-- The messages `agent.message` accepted for the harness of a terminal pane. A row is written in
-- the transaction that answers the sender, so a message the sender was told of survives a restart.
-- `seq` is the order the engine accepted them in, whoever sent them. `message_id` is the short id
-- of the header, without its `m:`. `recipient` and `source` are the `AgentMessageSource` of the two
-- panes at that moment; `source` is absent for a note of the engine. The sender's
-- `idempotency_key` makes a repeat of its request find the row. `text` is the reduced text, with no
-- header. `delivery` and `reason` are what the sender was told, and `changed_ms` is when `state`
-- last changed. `attempts` counts the times the engine began to type it, and `input_key` is the key
-- of the terminal input of the last one. The states are those of `terminal_messages.rs`, which
-- refuses one it does not know.
CREATE TABLE IF NOT EXISTS terminal_messages (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  id TEXT NOT NULL UNIQUE CHECK(length(id) BETWEEN 1 AND 128),
  message_id TEXT NOT NULL UNIQUE CHECK(length(message_id) BETWEEN 1 AND 16),
  pane_id TEXT NOT NULL,
  recipient TEXT NOT NULL,
  source_pane_id TEXT,
  source TEXT,
  idempotency_key TEXT,
  text TEXT NOT NULL,
  accepted_ms INTEGER NOT NULL,
  changed_ms INTEGER NOT NULL,
  state TEXT NOT NULL,
  delivery TEXT NOT NULL,
  reason TEXT,
  attempts INTEGER NOT NULL DEFAULT 0 CHECK(attempts >= 0),
  input_key TEXT,
  UNIQUE(source_pane_id, idempotency_key)
);
CREATE INDEX IF NOT EXISTS terminal_messages_pane ON terminal_messages(pane_id, state, seq);
CREATE INDEX IF NOT EXISTS terminal_messages_age ON terminal_messages(state, accepted_ms);

PRAGMA user_version = 43;
