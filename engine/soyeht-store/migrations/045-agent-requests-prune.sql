-- Prune finds old answered requests without scanning open ones or reading params.
CREATE INDEX IF NOT EXISTS agent_requests_answered
  ON agent_requests(expires_ms, pane_id)
  WHERE result IS NOT NULL;
-- Requests answered before this migration with the maximum expiry (terminal/wait_for_exit)
-- get the present time so they are pruned after a day too.
UPDATE agent_requests
  SET expires_ms = CAST(strftime('%s', 'now') AS INTEGER) * 1000
  WHERE result IS NOT NULL AND expires_ms = 9223372036854775807;

PRAGMA user_version = 45;
