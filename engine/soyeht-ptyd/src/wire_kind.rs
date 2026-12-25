//! The error kinds the supervisor sends in `Response::Error`.
//!
//! This is the supervisor's own vocabulary, separate from the engine's error codes in
//! `contracts/protocol.json` (ADR 0003): some spellings are equal, but the engine maps a
//! supervisor kind to its own code. Both sides name a kind through these constants.

pub const UNAUTHORIZED: &str = "unauthorized";
pub const VERSION_UNSUPPORTED: &str = "version_unsupported";
pub const STALE_ENGINE_GENERATION: &str = "stale_engine_generation";
pub const ENGINE_CONNECTED: &str = "engine_connected";
pub const ALREADY_AUTHENTICATED: &str = "already_authenticated";
pub const OPERATION_FAILED: &str = "operation_failed";
pub const IDEMPOTENCY_CONFLICT: &str = "idempotency_conflict";
pub const SPAWN_FAILED: &str = "spawn_failed";
/// A spawn the system refused for a reason repeating cannot fix: the folder or the program is
/// not there, or is not allowed.
pub const SPAWN_REFUSED: &str = "spawn_refused";
/// A spawn that failed because the supervisor has no descriptor left to give: the person's panes
/// need more than the limit of open files allows. It passes when a pane closes.
pub const TOO_MANY_OPEN_FILES: &str = "too_many_open_files";
pub const NOT_FOUND: &str = "not_found";
pub const WRONG_PROCESS_KIND: &str = "wrong_process_kind";
pub const INVALID_PARAMS: &str = "invalid_params";
pub const PROCESS_EXITED: &str = "process_exited";
/// A guarded input that was not written, not even in part: the process it named does not have the
/// terminal any more, or the supervisor could not tell (ADR 0205).
pub const FOREGROUND_CHANGED: &str = "foreground_changed";
/// An input that was not written because the engine has left too many receipts unconfirmed.
pub const INPUT_PENDING_LIMIT: &str = "input_pending_limit";
pub const INPUT_TOO_LARGE: &str = "input_too_large";
pub const ACK_AHEAD: &str = "ack_ahead";
pub const CURSOR_AHEAD: &str = "cursor_ahead";
pub const INVALID_OFFSET: &str = "invalid_offset";
pub const OUTPUT_OFFSET_OVERFLOW: &str = "output_offset_overflow";
