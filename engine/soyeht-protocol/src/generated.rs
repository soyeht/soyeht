// Generated from contracts/protocol.json. Do not edit.
pub type JsonValue = serde_json::Value;
pub type Id = String;
pub type Decimal = String;
pub type ByteString = String;
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Role {
    #[serde(rename = "human_local")]
    HumanLocal,
    #[serde(rename = "human_device")]
    HumanDevice,
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "chief")]
    Chief,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AgentPaneRole {
    #[serde(rename = "worker")]
    Worker,
    #[serde(rename = "chief")]
    Chief,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PaneMode {
    #[serde(rename = "terminal")]
    Terminal,
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "editor")]
    Editor,
    #[serde(rename = "web")]
    Web,
    #[serde(rename = "writing")]
    Writing,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PaneState {
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "working")]
    Working,
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "waiting_for_you")]
    WaitingForYou,
    #[serde(rename = "cancelling")]
    Cancelling,
    #[serde(rename = "no_signal")]
    NoSignal,
    #[serde(rename = "recovering")]
    Recovering,
    #[serde(rename = "dead")]
    Dead,
    #[serde(rename = "unknown")]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum StateSource {
    #[serde(rename = "protocol")]
    Protocol,
    #[serde(rename = "hook")]
    Hook,
    #[serde(rename = "osc")]
    Osc,
    #[serde(rename = "screen")]
    Screen,
    #[serde(rename = "none")]
    None,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SnapshotSection {
    #[serde(rename = "workspaces")]
    Workspaces,
    #[serde(rename = "panes")]
    Panes,
    #[serde(rename = "tasks")]
    Tasks,
    #[serde(rename = "requests")]
    Requests,
    #[serde(rename = "attention")]
    Attention,
    #[serde(rename = "loops")]
    Loops,
    #[serde(rename = "devices")]
    Devices,
    #[serde(rename = "capabilities")]
    Capabilities,
    #[serde(rename = "streams")]
    Streams,
    #[serde(rename = "files")]
    Files,
    #[serde(rename = "writing")]
    Writing,
    #[serde(rename = "trust")]
    Trust,
    #[serde(rename = "moves")]
    Moves,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ErrorKind {
    #[serde(rename = "not_found")]
    NotFound,
    #[serde(rename = "invalid_params")]
    InvalidParams,
    #[serde(rename = "unauthorized")]
    Unauthorized,
    #[serde(rename = "forbidden_role")]
    ForbiddenRole,
    #[serde(rename = "pane_busy")]
    PaneBusy,
    #[serde(rename = "task_has_owner")]
    TaskHasOwner,
    #[serde(rename = "transition_refused")]
    TransitionRefused,
    #[serde(rename = "stale_version")]
    StaleVersion,
    #[serde(rename = "idempotency_conflict")]
    IdempotencyConflict,
    #[serde(rename = "harness_unavailable")]
    HarnessUnavailable,
    #[serde(rename = "needs_login")]
    NeedsLogin,
    #[serde(rename = "cursor_too_old")]
    CursorTooOld,
    #[serde(rename = "resync_required")]
    ResyncRequired,
    #[serde(rename = "slow_consumer")]
    SlowConsumer,
    #[serde(rename = "protocol_version_unsupported")]
    ProtocolVersionUnsupported,
    #[serde(rename = "disk_full")]
    DiskFull,
    #[serde(rename = "ptyd_unavailable")]
    PtydUnavailable,
    #[serde(rename = "stale_engine_generation")]
    StaleEngineGeneration,
    #[serde(rename = "internal_error")]
    InternalError,
    #[serde(rename = "snapshot_too_large")]
    SnapshotTooLarge,
    #[serde(rename = "engine_identity_changed")]
    EngineIdentityChanged,
    #[serde(rename = "stale_attempt")]
    StaleAttempt,
    #[serde(rename = "dependency_cycle")]
    DependencyCycle,
    #[serde(rename = "dependency_open")]
    DependencyOpen,
    #[serde(rename = "rate_limited")]
    RateLimited,
    #[serde(rename = "stale_reference")]
    StaleReference,
    #[serde(rename = "human_took_over")]
    HumanTookOver,
    #[serde(rename = "web_host_unavailable")]
    WebHostUnavailable,
    #[serde(rename = "navigation_refused")]
    NavigationRefused,
    #[serde(rename = "writing_kind_refused")]
    WritingKindRefused,
    #[serde(rename = "writing_limit_exceeded")]
    WritingLimitExceeded,
    #[serde(rename = "writing_sidecar_conflict")]
    WritingSidecarConflict,
    #[serde(rename = "writing_line_not_found")]
    WritingLineNotFound,
    #[serde(rename = "writing_scene_not_found")]
    WritingSceneNotFound,
    #[serde(rename = "writing_section_refused")]
    WritingSectionRefused,
    #[serde(rename = "harness_switch_failed")]
    HarnessSwitchFailed,
    #[serde(rename = "attachment_limit_exceeded")]
    AttachmentLimitExceeded,
    #[serde(rename = "platform_unsupported")]
    PlatformUnsupported,
    #[serde(rename = "git_unavailable")]
    GitUnavailable,
    #[serde(rename = "file_not_text")]
    FileNotText,
    #[serde(rename = "file_too_large")]
    FileTooLarge,
    #[serde(rename = "adapter_not_acknowledged")]
    AdapterNotAcknowledged,
    #[serde(rename = "workspace_folder_missing")]
    WorkspaceFolderMissing,
    #[serde(rename = "push_unavailable")]
    PushUnavailable,
    #[serde(rename = "ink_unsupported")]
    InkUnsupported,
    #[serde(rename = "ink_language_unavailable")]
    InkLanguageUnavailable,
    #[serde(rename = "ink_limit_exceeded")]
    InkLimitExceeded,
    #[serde(rename = "ink_recognition_failed")]
    InkRecognitionFailed,
    #[serde(rename = "pairing_code_invalid")]
    PairingCodeInvalid,
    #[serde(rename = "too_many_open_files")]
    TooManyOpenFiles,
    #[serde(rename = "move_refused")]
    MoveRefused,
    #[serde(rename = "terminal_only")]
    TerminalOnly,
    #[serde(rename = "harness_busy")]
    HarnessBusy,
    #[serde(rename = "folder_unanswered")]
    FolderUnanswered,
    #[serde(rename = "sender_unidentified")]
    SenderUnidentified,
    #[serde(rename = "connection_limit_reached")]
    ConnectionLimitReached,
    #[serde(rename = "input_left")]
    InputLeft,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RpcError {
    #[serde(rename = "code")]
    pub code: i64,
    #[serde(rename = "message")]
    pub message: String,
    #[serde(rename = "data")]
    pub data: ErrorData,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ErrorData {
    #[serde(rename = "kind")]
    pub kind: ErrorKind,
    #[serde(rename = "detail", skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(rename = "retryAfterSec", skip_serializing_if = "Option::is_none")]
    pub retry_after_sec: Option<u32>,
    #[serde(rename = "moveReason", skip_serializing_if = "Option::is_none")]
    pub move_reason: Option<MoveRefusal>,
    #[serde(rename = "side", skip_serializing_if = "Option::is_none")]
    pub side: Option<MoveSide>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Actor {
    #[serde(rename = "role")]
    pub role: Role,
    #[serde(rename = "client")]
    pub client: String,
    #[serde(rename = "deviceId", skip_serializing_if = "Option::is_none")]
    pub device_id: Option<Id>,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WorkspacePaneLayoutMode {
    #[serde(rename = "automatic")]
    Automatic,
    #[serde(rename = "custom")]
    Custom,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WorkspacePaneLayoutKind {
    #[serde(rename = "terminal")]
    Terminal,
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "editor")]
    Editor,
    #[serde(rename = "web")]
    Web,
    #[serde(rename = "text")]
    Text,
    #[serde(rename = "presentation")]
    Presentation,
    #[serde(rename = "screenplay")]
    Screenplay,
    #[serde(rename = "unknown_writing")]
    UnknownWriting,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WorkspacePaneLayoutAxis {
    #[serde(rename = "horizontal")]
    Horizontal,
    #[serde(rename = "vertical")]
    Vertical,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspacePaneLayoutLeaf {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "kind")]
    pub kind: WorkspacePaneLayoutKind,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspacePaneLayoutBranch {
    #[serde(rename = "weight")]
    pub weight: f64,
    #[serde(rename = "node")]
    pub node: WorkspacePaneLayoutNode,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspacePaneLayoutCompanion {
    #[serde(rename = "writingPaneId")]
    pub writing_pane_id: Id,
    #[serde(rename = "agentPaneId")]
    pub agent_pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspacePaneLayoutSplit {
    #[serde(rename = "axis")]
    pub axis: WorkspacePaneLayoutAxis,
    #[serde(rename = "children")]
    pub children: Vec<WorkspacePaneLayoutBranch>,
    #[serde(rename = "companion", skip_serializing_if = "Option::is_none")]
    pub companion: Option<WorkspacePaneLayoutCompanion>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum WorkspacePaneLayoutNode {
    V0(WorkspacePaneLayoutLeaf),
    V1(WorkspacePaneLayoutSplit),
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspacePaneLayoutEnvelope {
    #[serde(rename = "version")]
    pub version: u32,
    #[serde(rename = "mode")]
    pub mode: WorkspacePaneLayoutMode,
    #[serde(rename = "tree", skip_serializing_if = "Option::is_none")]
    pub tree: Option<WorkspacePaneLayoutNode>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Workspace {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "layout")]
    pub layout: JsonValue,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pane {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "cwd")]
    pub cwd: String,
    #[serde(rename = "mode")]
    pub mode: PaneMode,
    #[serde(rename = "state")]
    pub state: PaneState,
    #[serde(rename = "source")]
    pub source: StateSource,
    #[serde(rename = "confidence")]
    pub confidence: f64,
    #[serde(rename = "phrase")]
    pub phrase: String,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "cols")]
    pub cols: u32,
    #[serde(rename = "rows")]
    pub rows: u32,
    #[serde(rename = "record")]
    pub record: bool,
    #[serde(rename = "experimentCapture", skip_serializing_if = "Option::is_none")]
    pub experiment_capture: Option<PaneExperimentCapture>,
    #[serde(rename = "pid", skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(rename = "exitCode", skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    #[serde(rename = "streamId", skip_serializing_if = "Option::is_none")]
    pub stream_id: Option<Id>,
    #[serde(rename = "agent", skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentSession>,
    #[serde(rename = "url", skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(rename = "title", skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(rename = "viewport", skip_serializing_if = "Option::is_none")]
    pub viewport: Option<WebViewport>,
    #[serde(rename = "projectPath", skip_serializing_if = "Option::is_none")]
    pub project_path: Option<String>,
    #[serde(rename = "incognito", skip_serializing_if = "Option::is_none")]
    pub incognito: Option<bool>,
    #[serde(rename = "webSession", skip_serializing_if = "Option::is_none")]
    pub web_session: Option<WebSessionState>,
    #[serde(rename = "writingKind", skip_serializing_if = "Option::is_none")]
    pub writing_kind: Option<WritingKind>,
    #[serde(rename = "writingSection", skip_serializing_if = "Option::is_none")]
    pub writing_section: Option<WritingSection>,
    #[serde(rename = "terminalHarness", skip_serializing_if = "Option::is_none")]
    pub terminal_harness: Option<TerminalHarness>,
    #[serde(rename = "move", skip_serializing_if = "Option::is_none")]
    pub r#move: Option<PaneMove>,
    #[serde(rename = "arrival", skip_serializing_if = "Option::is_none")]
    pub arrival: Option<PaneArrival>,
    #[serde(rename = "sizedBy", skip_serializing_if = "Option::is_none")]
    pub sized_by: Option<PaneSizedBy>,
    #[serde(rename = "terminalMessages", skip_serializing_if = "Option::is_none")]
    pub terminal_messages: Option<Vec<TerminalMessageItem>>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Device {
    #[serde(rename = "deviceId")]
    pub device_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "fingerprint")]
    pub fingerprint: String,
    #[serde(rename = "revoked")]
    pub revoked: bool,
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub kind: Option<DeviceKind>,
    #[serde(rename = "addedAt", skip_serializing_if = "Option::is_none")]
    pub added_at: Option<String>,
    #[serde(rename = "node", skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StreamInfo {
    #[serde(rename = "streamId")]
    pub stream_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "firstRetainedOffset")]
    pub first_retained_offset: Decimal,
    #[serde(rename = "nextOffset")]
    pub next_offset: Decimal,
    #[serde(rename = "binaryPaneRef")]
    pub binary_pane_ref: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PtydStatus {
    #[serde(rename = "connected")]
    pub connected: bool,
    #[serde(rename = "version")]
    pub version: u32,
    #[serde(rename = "generation")]
    pub generation: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DbStatus {
    #[serde(rename = "id")]
    pub id: Id,
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StreamCursor {
    #[serde(rename = "streamId")]
    pub stream_id: Id,
    #[serde(rename = "offset")]
    pub offset: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum ReplayFrom {
    V0(TailSelector),
    V1(StreamCursor),
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Welcome {
    #[serde(rename = "engineVersion")]
    pub engine_version: String,
    #[serde(rename = "protocolVersion")]
    pub protocol_version: u32,
    #[serde(rename = "connectionId")]
    pub connection_id: Id,
    #[serde(rename = "role")]
    pub role: Role,
    #[serde(rename = "capabilities")]
    pub capabilities: Vec<String>,
    #[serde(rename = "dbId")]
    pub db_id: Id,
    #[serde(rename = "engineProof", skip_serializing_if = "Option::is_none")]
    pub engine_proof: Option<ByteString>,
    #[serde(rename = "machine", skip_serializing_if = "Option::is_none")]
    pub machine: Option<EngineMachine>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MachineSystem {
    #[serde(rename = "macos")]
    Macos,
    #[serde(rename = "linux")]
    Linux,
    #[serde(rename = "windows")]
    Windows,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EngineMachine {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "system")]
    pub system: MachineSystem,
    #[serde(rename = "architecture", skip_serializing_if = "Option::is_none")]
    pub architecture: Option<String>,
    #[serde(rename = "user", skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Empty {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HelloParams {
    #[serde(rename = "client")]
    pub client: String,
    #[serde(rename = "clientVersion")]
    pub client_version: String,
    #[serde(rename = "protocolVersion")]
    pub protocol_version: u32,
    #[serde(rename = "deviceToken", skip_serializing_if = "Option::is_none")]
    pub device_token: Option<String>,
    #[serde(rename = "proof", skip_serializing_if = "Option::is_none")]
    pub proof: Option<ByteString>,
    #[serde(rename = "clientNonce", skip_serializing_if = "Option::is_none")]
    pub client_nonce: Option<ByteString>,
    #[serde(rename = "binding", skip_serializing_if = "Option::is_none")]
    pub binding: Option<String>,
    #[serde(rename = "capabilities", skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Vec<ClientCapability>>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StateSnapshotParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StateSnapshotResult {
    #[serde(rename = "snapshotId")]
    pub snapshot_id: Id,
    #[serde(rename = "cursor")]
    pub cursor: Decimal,
    #[serde(rename = "parts")]
    pub parts: u32,
    #[serde(rename = "focus", skip_serializing_if = "Option::is_none")]
    pub focus: Option<ClientFocus>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EventsSubscribeParams {
    #[serde(rename = "since")]
    pub since: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EventsSubscribeResult {
    #[serde(rename = "subscriptionId")]
    pub subscription_id: Id,
    #[serde(rename = "through")]
    pub through: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceListParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceListResult {
    #[serde(rename = "items")]
    pub items: Vec<Workspace>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceCreateParams {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceCreateResult {
    #[serde(rename = "workspace")]
    pub workspace: Workspace,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceRenameParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceRenameResult {
    #[serde(rename = "workspace")]
    pub workspace: Workspace,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceLayoutSetParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "layout")]
    pub layout: WorkspacePaneLayoutEnvelope,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceLayoutSetResult {
    #[serde(rename = "workspace")]
    pub workspace: Workspace,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceCloseParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceCloseResult {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceFocusParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceFocusResult {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneCreateParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "mode")]
    pub mode: PaneMode,
    #[serde(rename = "cwd", skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(rename = "name", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "cols", skip_serializing_if = "Option::is_none")]
    pub cols: Option<u32>,
    #[serde(rename = "rows", skip_serializing_if = "Option::is_none")]
    pub rows: Option<u32>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
    #[serde(rename = "harness", skip_serializing_if = "Option::is_none")]
    pub harness: Option<Id>,
    #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(rename = "effort", skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(rename = "permissionMode", skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<Id>,
    #[serde(
        rename = "acknowledgedPackage",
        skip_serializing_if = "Option::is_none"
    )]
    pub acknowledged_package: Option<String>,
    #[serde(rename = "url", skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(rename = "incognito", skip_serializing_if = "Option::is_none")]
    pub incognito: Option<bool>,
    #[serde(rename = "path", skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(rename = "writingKind", skip_serializing_if = "Option::is_none")]
    pub writing_kind: Option<WritingKind>,
    #[serde(rename = "writingSection", skip_serializing_if = "Option::is_none")]
    pub writing_section: Option<WritingSection>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneCreateResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneCloseParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneCloseResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneFocusParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneFocusResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneRenameParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneRenameResult {
    #[serde(rename = "pane")]
    pub pane: Pane,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneResizeParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "cols")]
    pub cols: u32,
    #[serde(rename = "rows")]
    pub rows: u32,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneResizeResult {
    #[serde(rename = "cols")]
    pub cols: u32,
    #[serde(rename = "rows")]
    pub rows: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneInputParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "bytes")]
    pub bytes: ByteString,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneInputResult {
    #[serde(rename = "acceptedBytes")]
    pub accepted_bytes: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneStreamSubscribeParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "from")]
    pub from: ReplayFrom,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneStreamUnsubscribeParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneRecordSetParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "on")]
    pub on: bool,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneRecordSetResult {
    #[serde(rename = "on")]
    pub on: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneExperimentCapture {
    #[serde(rename = "on")]
    pub on: bool,
    #[serde(rename = "failure", skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneExperimentSetParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "on")]
    pub on: bool,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneExperimentSetResult {
    #[serde(rename = "capture")]
    pub capture: PaneExperimentCapture,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneExperimentDeleteParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneExperimentDeleteResult {
    #[serde(rename = "files")]
    pub files: u32,
    #[serde(rename = "bytes")]
    pub bytes: Decimal,
    #[serde(rename = "nothingRemained")]
    pub nothing_remained: bool,
    #[serde(rename = "exportsPath", skip_serializing_if = "Option::is_none")]
    pub exports_path: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneExperimentExportParams {
    #[serde(rename = "paneIds")]
    pub pane_ids: Vec<Id>,
    #[serde(rename = "fromMs")]
    pub from_ms: Decimal,
    #[serde(rename = "toMs")]
    pub to_ms: Decimal,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneExperimentSkippedSource {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    #[serde(rename = "segments")]
    pub segments: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneExperimentExportResult {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "rows")]
    pub rows: u32,
    #[serde(rename = "bytes")]
    pub bytes: Decimal,
    #[serde(rename = "sha256")]
    pub sha256: String,
    #[serde(rename = "actualFromMs", skip_serializing_if = "Option::is_none")]
    pub actual_from_ms: Option<Decimal>,
    #[serde(rename = "actualToMs", skip_serializing_if = "Option::is_none")]
    pub actual_to_ms: Option<Decimal>,
    #[serde(
        rename = "staleTemporaryFilesRemoved",
        skip_serializing_if = "Option::is_none"
    )]
    pub stale_temporary_files_removed: Option<u32>,
    #[serde(
        rename = "staleTemporaryBytesRemoved",
        skip_serializing_if = "Option::is_none"
    )]
    pub stale_temporary_bytes_removed: Option<Decimal>,
    #[serde(rename = "skippedSources", skip_serializing_if = "Option::is_none")]
    pub skipped_sources: Option<Vec<PaneExperimentSkippedSource>>,
    #[serde(
        rename = "skippedSourceNotice",
        skip_serializing_if = "Option::is_none"
    )]
    pub skipped_source_notice: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DevicePairStartParams {
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
    #[serde(rename = "confirmTailnet", skip_serializing_if = "Option::is_none")]
    pub confirm_tailnet: Option<bool>,
    #[serde(rename = "confirmTailnetPin", skip_serializing_if = "Option::is_none")]
    pub confirm_tailnet_pin: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DevicePairStartResult {
    #[serde(rename = "code")]
    pub code: String,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
    #[serde(rename = "uri")]
    pub uri: String,
    #[serde(rename = "qr", skip_serializing_if = "Option::is_none")]
    pub qr: Option<String>,
    #[serde(rename = "reachability", skip_serializing_if = "Option::is_none")]
    pub reachability: Option<EngineReachability>,
    #[serde(rename = "tailnetChanged", skip_serializing_if = "Option::is_none")]
    pub tailnet_changed: Option<bool>,
    #[serde(rename = "tailnetName", skip_serializing_if = "Option::is_none")]
    pub tailnet_name: Option<String>,
    #[serde(rename = "tailnetPin", skip_serializing_if = "Option::is_none")]
    pub tailnet_pin: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DevicePairDecideParams {
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "approve")]
    pub approve: bool,
    #[serde(rename = "approvalCode", skip_serializing_if = "Option::is_none")]
    pub approval_code: Option<String>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DevicePairDecideResult {
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "approved")]
    pub approved: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceListParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceListResult {
    #[serde(rename = "items")]
    pub items: Vec<Device>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceRevokeParams {
    #[serde(rename = "deviceId")]
    pub device_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceRevokeResult {
    #[serde(rename = "deviceId")]
    pub device_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceNoticeListParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceNoticeListResult {
    #[serde(rename = "items")]
    pub items: Vec<Device>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceNoticeDismissParams {
    #[serde(rename = "through")]
    pub through: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceNoticeDismissResult {
    #[serde(rename = "through")]
    pub through: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DevicePanesListParams {
    #[serde(rename = "deviceId")]
    pub device_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DevicePanesListResult {
    #[serde(rename = "items")]
    pub items: Vec<Pane>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PushPlatform {
    #[serde(rename = "apns")]
    Apns,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PushEnvironment {
    #[serde(rename = "sandbox")]
    Sandbox,
    #[serde(rename = "production")]
    Production,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PushRegisterParams {
    #[serde(rename = "platform")]
    pub platform: PushPlatform,
    #[serde(rename = "token")]
    pub token: String,
    #[serde(rename = "environment")]
    pub environment: PushEnvironment,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PushRegisterResult {
    #[serde(rename = "deviceId")]
    pub device_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PushUnregisterParams {
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PushUnregisterResult {
    #[serde(rename = "deviceId")]
    pub device_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PairBeginParams {
    #[serde(rename = "code", skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(rename = "codeId", skip_serializing_if = "Option::is_none")]
    pub code_id: Option<ByteString>,
    #[serde(rename = "deviceName")]
    pub device_name: String,
    #[serde(rename = "devicePublicKey")]
    pub device_public_key: ByteString,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
    #[serde(rename = "deviceKind", skip_serializing_if = "Option::is_none")]
    pub device_kind: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum DeviceKind {
    #[serde(rename = "phone")]
    Phone,
    #[serde(rename = "tablet")]
    Tablet,
    #[serde(rename = "computer")]
    Computer,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PairBeginResult {
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "challenge")]
    pub challenge: ByteString,
    #[serde(rename = "engineProof", skip_serializing_if = "Option::is_none")]
    pub engine_proof: Option<ByteString>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PairProveParams {
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "proof")]
    pub proof: ByteString,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PairProveResult {
    #[serde(rename = "status")]
    pub status: String,
    #[serde(rename = "approvalCode", skip_serializing_if = "Option::is_none")]
    pub approval_code: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum EngineReachabilityReason {
    #[serde(rename = "tailnet_address_not_found")]
    TailnetAddressNotFound,
    #[serde(rename = "tailnet_lookup_failed")]
    TailnetLookupFailed,
    #[serde(rename = "tailnet_listen_failed")]
    TailnetListenFailed,
    #[serde(rename = "tailnet_port_in_use")]
    TailnetPortInUse,
    #[serde(rename = "loopback_only")]
    LoopbackOnly,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EngineReachability {
    #[serde(rename = "remote")]
    pub remote: bool,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<EngineReachabilityReason>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EngineStatusParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EngineStatusResult {
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "ptyd")]
    pub ptyd: PtydStatus,
    #[serde(rename = "db")]
    pub db: DbStatus,
    #[serde(rename = "reachability", skip_serializing_if = "Option::is_none")]
    pub reachability: Option<EngineReachability>,
    #[serde(
        rename = "keepsRunningAfterLogout",
        skip_serializing_if = "Option::is_none"
    )]
    pub keeps_running_after_logout: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ReadinessSystem {
    #[serde(rename = "macos")]
    Macos,
    #[serde(rename = "debian")]
    Debian,
    #[serde(rename = "fedora")]
    Fedora,
    #[serde(rename = "windows")]
    Windows,
    #[serde(rename = "other")]
    Other,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ReadinessKind {
    #[serde(rename = "tool")]
    Tool,
    #[serde(rename = "harness")]
    Harness,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ReadinessItem {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "kind")]
    pub kind: ReadinessKind,
    #[serde(rename = "required")]
    pub required: bool,
    #[serde(rename = "found")]
    pub found: bool,
    #[serde(rename = "hint", skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(rename = "note", skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EngineReadinessParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EngineReadinessResult {
    #[serde(rename = "system")]
    pub system: ReadinessSystem,
    #[serde(rename = "items")]
    pub items: Vec<ReadinessItem>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SettingsGetParams {
    #[serde(rename = "key")]
    pub key: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SettingsGetResult {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "value")]
    pub value: JsonValue,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SettingsSetParams {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "value")]
    pub value: JsonValue,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SettingsSetResult {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "value")]
    pub value: JsonValue,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PowerStatusParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PowerState {
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "held")]
    Held,
    #[serde(rename = "paused")]
    Paused,
    #[serde(rename = "unsupported")]
    Unsupported,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "needs_approval")]
    NeedsApproval,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PowerPauseReason {
    #[serde(rename = "battery_floor")]
    BatteryFloor,
    #[serde(rename = "battery_only")]
    BatteryOnly,
    #[serde(rename = "no_agent_working")]
    NoAgentWorking,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PowerStatus {
    #[serde(rename = "keepAwake")]
    pub keep_awake: bool,
    #[serde(rename = "state")]
    pub state: PowerState,
    #[serde(rename = "pausedReason", skip_serializing_if = "Option::is_none")]
    pub paused_reason: Option<PowerPauseReason>,
    #[serde(rename = "releaseAt", skip_serializing_if = "Option::is_none")]
    pub release_at: Option<String>,
    #[serde(rename = "lidCovered")]
    pub lid_covered: bool,
    #[serde(rename = "batteryPercent", skip_serializing_if = "Option::is_none")]
    pub battery_percent: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum RenderedViewState {
    #[serde(rename = "unbound")]
    Unbound,
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "live")]
    Live,
    #[serde(rename = "unreadable")]
    Unreadable,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum RenderedItemKind {
    #[serde(rename = "user_message")]
    UserMessage,
    #[serde(rename = "assistant_text")]
    AssistantText,
    #[serde(rename = "tool_call")]
    ToolCall,
    #[serde(rename = "permission_request")]
    PermissionRequest,
    #[serde(rename = "turn_end")]
    TurnEnd,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RenderedItem {
    #[serde(rename = "localId")]
    pub local_id: Id,
    #[serde(rename = "seq")]
    pub seq: Decimal,
    #[serde(rename = "order")]
    pub order: Decimal,
    #[serde(rename = "kind")]
    pub kind: RenderedItemKind,
    #[serde(rename = "at", skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(rename = "text", skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(rename = "truncated", skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
    #[serde(rename = "tool", skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolCall>,
    #[serde(rename = "options", skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<PermissionOption>>,
    #[serde(rename = "stopReason", skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<TurnStopReason>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneViewReadParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "afterSeq", skip_serializing_if = "Option::is_none")]
    pub after_seq: Option<Decimal>,
    #[serde(rename = "epoch", skip_serializing_if = "Option::is_none")]
    pub epoch: Option<String>,
    #[serde(rename = "limit", skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneViewBindParams {
    #[serde(rename = "harness")]
    pub harness: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "transcriptPath", skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
    #[serde(rename = "source", skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(rename = "attemptId", skip_serializing_if = "Option::is_none")]
    pub attempt_id: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneViewBindResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "harness")]
    pub harness: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PaneViewAskEvent {
    #[serde(rename = "asked")]
    Asked,
    #[serde(rename = "settled")]
    Settled,
    #[serde(rename = "working")]
    Working,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneViewAskParams {
    #[serde(rename = "harness")]
    pub harness: String,
    #[serde(rename = "event")]
    pub event: PaneViewAskEvent,
    #[serde(rename = "tool", skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(rename = "summary", skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(rename = "truncated", skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
    #[serde(rename = "turnEnded", skip_serializing_if = "Option::is_none")]
    pub turn_ended: Option<bool>,
    #[serde(rename = "promptSent", skip_serializing_if = "Option::is_none")]
    pub prompt_sent: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneViewAskResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "shown")]
    pub shown: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneViewAnswerParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "itemId")]
    pub item_id: Id,
    #[serde(rename = "optionId")]
    pub option_id: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneViewSayParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "epoch")]
    pub epoch: String,
    #[serde(rename = "afterSeq")]
    pub after_seq: Decimal,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneViewSayResult {
    #[serde(rename = "acceptedBytes")]
    pub accepted_bytes: u32,
    #[serde(rename = "complete")]
    pub complete: bool,
    #[serde(rename = "refused", skip_serializing_if = "Option::is_none")]
    pub refused: Option<ErrorKind>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneViewPage {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "harness", skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    #[serde(rename = "state")]
    pub state: RenderedViewState,
    #[serde(rename = "items")]
    pub items: Vec<RenderedItem>,
    #[serde(rename = "epoch")]
    pub epoch: String,
    #[serde(rename = "lastSeq")]
    pub last_seq: Decimal,
    #[serde(rename = "hasMore")]
    pub has_more: bool,
    #[serde(rename = "earlier")]
    pub earlier: bool,
    #[serde(rename = "reset")]
    pub reset: bool,
    #[serde(rename = "ignoredRecords")]
    pub ignored_records: u32,
    #[serde(rename = "reportsQuestions", skip_serializing_if = "Option::is_none")]
    pub reports_questions: Option<bool>,
    #[serde(rename = "started", skip_serializing_if = "Option::is_none")]
    pub started: Option<bool>,
    #[serde(rename = "idle", skip_serializing_if = "Option::is_none")]
    pub idle: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneViewChangedEvent {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "state")]
    pub state: RenderedViewState,
    #[serde(rename = "lastSeq")]
    pub last_seq: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AuthChallengeEvent {
    #[serde(rename = "nonce")]
    pub nonce: ByteString,
    #[serde(rename = "engineId")]
    pub engine_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StateSnapshotPartEvent {
    #[serde(rename = "snapshotId")]
    pub snapshot_id: Id,
    #[serde(rename = "index")]
    pub index: u32,
    #[serde(rename = "of")]
    pub of: u32,
    #[serde(rename = "section")]
    pub section: SnapshotSection,
    #[serde(rename = "data")]
    pub data: JsonValue,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceCreatedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspace")]
    pub workspace: Workspace,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceRenamedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspace")]
    pub workspace: Workspace,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceLayoutUpdatedEvent {
    #[serde(rename = "workspace")]
    pub workspace: Workspace,
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceClosedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneCreatedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "pane")]
    pub pane: Pane,
    #[serde(rename = "file", skip_serializing_if = "Option::is_none")]
    pub file: Option<FileDocument>,
    #[serde(rename = "writingDocument", skip_serializing_if = "Option::is_none")]
    pub writing_document: Option<WritingDocument>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneRenamedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "pane")]
    pub pane: Pane,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneClosedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneStateChangedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "state")]
    pub state: PaneState,
    #[serde(rename = "confidence")]
    pub confidence: f64,
    #[serde(rename = "phrase")]
    pub phrase: String,
    #[serde(rename = "source")]
    pub source: StateSource,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StreamSize {
    #[serde(rename = "fromOffset")]
    pub from_offset: Decimal,
    #[serde(rename = "cols")]
    pub cols: u32,
    #[serde(rename = "rows")]
    pub rows: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StreamResizedEvent {
    #[serde(rename = "streamId")]
    pub stream_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "size")]
    pub size: StreamSize,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StreamReplayStartEvent {
    #[serde(rename = "streamId")]
    pub stream_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "fromOffset")]
    pub from_offset: Decimal,
    #[serde(rename = "toOffset")]
    pub to_offset: Decimal,
    #[serde(rename = "reset")]
    pub reset: bool,
    #[serde(rename = "sizes", skip_serializing_if = "Option::is_none")]
    pub sizes: Option<Vec<StreamSize>>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StreamReplayDoneEvent {
    #[serde(rename = "streamId")]
    pub stream_id: Id,
    #[serde(rename = "nextOffset")]
    pub next_offset: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StreamGapEvent {
    #[serde(rename = "streamId")]
    pub stream_id: Id,
    #[serde(rename = "fromOffset")]
    pub from_offset: Decimal,
    #[serde(rename = "toOffset")]
    pub to_offset: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DevicePairRequestedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "deviceName")]
    pub device_name: String,
    #[serde(rename = "fingerprint")]
    pub fingerprint: String,
    #[serde(rename = "deviceKind", skip_serializing_if = "Option::is_none")]
    pub device_kind: Option<DeviceKind>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DevicePairedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "device")]
    pub device: Device,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DevicePairTailnetChangedEvent {
    #[serde(rename = "tailnetChanged")]
    pub tailnet_changed: bool,
    #[serde(rename = "tailnetName", skip_serializing_if = "Option::is_none")]
    pub tailnet_name: Option<String>,
    #[serde(rename = "tailnetPin", skip_serializing_if = "Option::is_none")]
    pub tailnet_pin: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceRevokedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "deviceId")]
    pub device_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PairResultEvent {
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "approved")]
    pub approved: bool,
    #[serde(rename = "deviceToken", skip_serializing_if = "Option::is_none")]
    pub device_token: Option<String>,
    #[serde(rename = "deviceId", skip_serializing_if = "Option::is_none")]
    pub device_id: Option<Id>,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EngineUpdatingEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "generation")]
    pub generation: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EngineRestartedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "generation")]
    pub generation: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PtydReconnectedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "generation")]
    pub generation: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PtydLostEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "reason")]
    pub reason: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TailSelector {
    #[serde(rename = "tail")]
    Tail,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum RpcVersion {
    #[serde(rename = "2.0")]
    V20,
}
pub type RpcStringId = String;
pub type RpcNumericId = i64;
pub type RpcNullId = ();
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum RpcId {
    V0(RpcStringId),
    V1(RpcNumericId),
    V2(RpcNullId),
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RequestEnvelope {
    #[serde(rename = "jsonrpc")]
    pub jsonrpc: RpcVersion,
    #[serde(rename = "id")]
    pub id: RpcId,
    #[serde(rename = "method")]
    pub method: String,
    #[serde(rename = "params")]
    pub params: JsonValue,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NotificationEnvelope {
    #[serde(rename = "jsonrpc")]
    pub jsonrpc: RpcVersion,
    #[serde(rename = "method")]
    pub method: String,
    #[serde(rename = "params")]
    pub params: JsonValue,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SuccessEnvelope {
    #[serde(rename = "jsonrpc")]
    pub jsonrpc: RpcVersion,
    #[serde(rename = "id")]
    pub id: RpcId,
    #[serde(rename = "result")]
    pub result: JsonValue,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ErrorEnvelope {
    #[serde(rename = "jsonrpc")]
    pub jsonrpc: RpcVersion,
    #[serde(rename = "id")]
    pub id: RpcId,
    #[serde(rename = "error")]
    pub error: RpcError,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneUpdatedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "pane")]
    pub pane: Pane,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SettingsChangedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "value")]
    pub value: JsonValue,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DevicePairPending {
    #[serde(rename = "kind")]
    pub kind: String,
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "deviceName")]
    pub device_name: String,
    #[serde(rename = "fingerprint")]
    pub fingerprint: String,
    #[serde(rename = "deviceKind", skip_serializing_if = "Option::is_none")]
    pub device_kind: Option<DeviceKind>,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ClientFocus {
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PromptOrigin {
    #[serde(rename = "human")]
    Human,
    #[serde(rename = "automatic")]
    Automatic,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PromptStatus {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "active")]
    Active,
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "cancelled")]
    Cancelled,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TranscriptRole {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "assistant")]
    Assistant,
    #[serde(rename = "system")]
    System,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TranscriptKind {
    #[serde(rename = "message")]
    Message,
    #[serde(rename = "thought")]
    Thought,
    #[serde(rename = "tool")]
    Tool,
    #[serde(rename = "terminal")]
    Terminal,
    #[serde(rename = "plan")]
    Plan,
    #[serde(rename = "usage")]
    Usage,
    #[serde(rename = "system")]
    System,
    #[serde(rename = "handover")]
    Handover,
    #[serde(rename = "subagent")]
    Subagent,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PermissionOptionKind {
    #[serde(rename = "allow_once")]
    AllowOnce,
    #[serde(rename = "allow_always")]
    AllowAlways,
    #[serde(rename = "reject_once")]
    RejectOnce,
    #[serde(rename = "reject_always")]
    RejectAlways,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PermissionResult {
    #[serde(rename = "selected")]
    Selected,
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "expired")]
    Expired,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ElicitationResult {
    #[serde(rename = "submitted")]
    Submitted,
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "expired")]
    Expired,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum DecisionBy {
    #[serde(rename = "mac")]
    Mac,
    #[serde(rename = "iphone")]
    Iphone,
    #[serde(rename = "rule")]
    Rule,
    #[serde(rename = "system")]
    System,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ProbeResult {
    #[serde(rename = "worked")]
    Worked,
    #[serde(rename = "unsupported")]
    Unsupported,
    #[serde(rename = "unauthenticated")]
    Unauthenticated,
    #[serde(rename = "inconclusive")]
    Inconclusive,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ConfigType {
    #[serde(rename = "select")]
    Select,
    #[serde(rename = "boolean")]
    Boolean,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ToolStatus {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "in_progress")]
    InProgress,
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "cancelled")]
    Cancelled,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PlanStatus {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "in_progress")]
    InProgress,
    #[serde(rename = "completed")]
    Completed,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PlanPriority {
    #[serde(rename = "high")]
    High,
    #[serde(rename = "medium")]
    Medium,
    #[serde(rename = "low")]
    Low,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SessionRecovery {
    #[serde(rename = "resumed")]
    Resumed,
    #[serde(rename = "new_session")]
    NewSession,
    #[serde(rename = "needs_login")]
    NeedsLogin,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum ConfigValue {
    V0(String),
    V1(bool),
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ConfigChoice {
    #[serde(rename = "value")]
    pub value: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "description", skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ConfigOption {
    #[serde(rename = "id")]
    pub id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "description", skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "category", skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(rename = "type")]
    pub r#type: ConfigType,
    #[serde(rename = "currentValue")]
    pub current_value: ConfigValue,
    #[serde(rename = "options")]
    pub options: Vec<ConfigChoice>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ConfigOperation {
    #[serde(rename = "operationId")]
    pub operation_id: Id,
    #[serde(rename = "configId")]
    pub config_id: Id,
    #[serde(rename = "value")]
    pub value: ConfigValue,
    #[serde(rename = "startedAt")]
    pub started_at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PromptItem {
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "origin")]
    pub origin: PromptOrigin,
    #[serde(rename = "status")]
    pub status: PromptStatus,
    #[serde(rename = "queuedAt")]
    pub queued_at: String,
    #[serde(rename = "generation", skip_serializing_if = "Option::is_none")]
    pub generation: Option<u32>,
    #[serde(rename = "attachments", skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<PromptAttachment>>,
    #[serde(rename = "agentMessage", skip_serializing_if = "Option::is_none")]
    pub agent_message: Option<AgentMessageSource>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AgentMessageKind {
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "terminal")]
    Terminal,
    #[serde(rename = "web")]
    Web,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TerminalHarness {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "version", skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentMessageSource {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "harness")]
    pub harness: String,
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub kind: Option<AgentMessageKind>,
    #[serde(rename = "workspaceName", skip_serializing_if = "Option::is_none")]
    pub workspace_name: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentListParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentListItem {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "harness")]
    pub harness: String,
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub kind: Option<AgentMessageKind>,
    #[serde(rename = "workspaceName", skip_serializing_if = "Option::is_none")]
    pub workspace_name: Option<String>,
    #[serde(rename = "canReceive", skip_serializing_if = "Option::is_none")]
    pub can_receive: Option<bool>,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<AgentMessageReason>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentListResult {
    #[serde(rename = "items")]
    pub items: Vec<AgentListItem>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentMessageParams {
    #[serde(rename = "targetPaneId", skip_serializing_if = "Option::is_none")]
    pub target_pane_id: Option<Id>,
    #[serde(rename = "targetName", skip_serializing_if = "Option::is_none")]
    pub target_name: Option<String>,
    #[serde(rename = "inReplyTo", skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<String>,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentMessageResult {
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "queued")]
    pub queued: bool,
    #[serde(rename = "messageId", skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(rename = "delivery", skip_serializing_if = "Option::is_none")]
    pub delivery: Option<AgentMessageDelivery>,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<AgentMessageReason>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AgentMessageDelivery {
    #[serde(rename = "typing_now")]
    TypingNow,
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(rename = "held")]
    Held,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AgentMessageReason {
    #[serde(rename = "busy")]
    Busy,
    #[serde(rename = "draft")]
    Draft,
    #[serde(rename = "question")]
    Question,
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "behind")]
    Behind,
    #[serde(rename = "not_running")]
    NotRunning,
    #[serde(rename = "turn_end")]
    TurnEnd,
    #[serde(rename = "by_hand")]
    ByHand,
    #[serde(rename = "unverified")]
    Unverified,
    #[serde(rename = "no_paste")]
    NoPaste,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TerminalMessageState {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "typing")]
    Typing,
    #[serde(rename = "typed")]
    Typed,
    #[serde(rename = "pasted")]
    Pasted,
    #[serde(rename = "delivered")]
    Delivered,
    #[serde(rename = "unconfirmed")]
    Unconfirmed,
    #[serde(rename = "needs_you")]
    NeedsYou,
    #[serde(rename = "dismissed")]
    Dismissed,
    #[serde(rename = "expired")]
    Expired,
    #[serde(rename = "closed")]
    Closed,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TerminalMessageItem {
    #[serde(rename = "messageId")]
    pub message_id: String,
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "source")]
    pub source: AgentMessageSource,
    #[serde(rename = "state")]
    pub state: TerminalMessageState,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<AgentMessageReason>,
    #[serde(rename = "preview")]
    pub preview: String,
    #[serde(rename = "acceptedAt")]
    pub accepted_at: String,
    #[serde(rename = "attempts")]
    pub attempts: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneMessageEvent {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "message")]
    pub message: TerminalMessageItem,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentMessageStatusParams {
    #[serde(rename = "messageId")]
    pub message_id: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentMessageStatusResult {
    #[serde(rename = "messageId")]
    pub message_id: String,
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "recipient")]
    pub recipient: AgentMessageSource,
    #[serde(rename = "state")]
    pub state: TerminalMessageState,
    #[serde(rename = "delivery", skip_serializing_if = "Option::is_none")]
    pub delivery: Option<AgentMessageDelivery>,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<AgentMessageReason>,
    #[serde(rename = "attempts")]
    pub attempts: u32,
    #[serde(rename = "acceptedAt")]
    pub accepted_at: String,
    #[serde(rename = "changedAt")]
    pub changed_at: String,
    #[serde(rename = "confirmable")]
    pub confirmable: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneMessagePasteParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "messageId")]
    pub message_id: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneMessagePasteResult {
    #[serde(rename = "messageId")]
    pub message_id: String,
    #[serde(rename = "state")]
    pub state: TerminalMessageState,
    #[serde(rename = "acceptedBytes")]
    pub accepted_bytes: u32,
    #[serde(rename = "complete")]
    pub complete: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneMessageDismissParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "messageId", skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(rename = "sourcePaneId", skip_serializing_if = "Option::is_none")]
    pub source_pane_id: Option<Id>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneMessageDismissResult {
    #[serde(rename = "messageIds")]
    pub message_ids: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AgentProblemKind {
    #[serde(rename = "tool_failed")]
    ToolFailed,
    #[serde(rename = "limit_reached")]
    LimitReached,
    #[serde(rename = "instruction_unclear")]
    InstructionUnclear,
    #[serde(rename = "environment_broken")]
    EnvironmentBroken,
    #[serde(rename = "other")]
    Other,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentReportProblemParams {
    #[serde(rename = "kind")]
    pub kind: AgentProblemKind,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentReportProblemResult {
    #[serde(rename = "attentionId")]
    pub attention_id: Id,
    #[serde(rename = "message")]
    pub message: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ChiefPaneMode {
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "terminal")]
    Terminal,
    #[serde(rename = "editor")]
    Editor,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentPaneOpenParams {
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "mode")]
    pub mode: ChiefPaneMode,
    #[serde(rename = "name", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "harness", skip_serializing_if = "Option::is_none")]
    pub harness: Option<Id>,
    #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(rename = "effort", skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(rename = "permissionMode", skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<Id>,
    #[serde(rename = "path", skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentPaneOpenResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PermissionOption {
    #[serde(rename = "optionId")]
    pub option_id: Id,
    #[serde(rename = "kind")]
    pub kind: PermissionOptionKind,
    #[serde(rename = "name")]
    pub name: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PermissionFileChange {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "oldText", skip_serializing_if = "Option::is_none")]
    pub old_text: Option<String>,
    #[serde(rename = "newText")]
    pub new_text: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PermissionToolArgument {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "value")]
    pub value: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PermissionPresentation {
    #[serde(rename = "targetPath", skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    #[serde(rename = "command", skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(rename = "executionDetails", skip_serializing_if = "Option::is_none")]
    pub execution_details: Option<Vec<String>>,
    #[serde(rename = "toolArguments", skip_serializing_if = "Option::is_none")]
    pub tool_arguments: Option<Vec<PermissionToolArgument>>,
    #[serde(rename = "fileChanges")]
    pub file_changes: Vec<PermissionFileChange>,
    #[serde(rename = "previewOmitted")]
    pub preview_omitted: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PermissionRequest {
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "detail")]
    pub detail: String,
    #[serde(rename = "presentation", skip_serializing_if = "Option::is_none")]
    pub presentation: Option<PermissionPresentation>,
    #[serde(rename = "options")]
    pub options: Vec<PermissionOption>,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub kind: Option<PermissionRequestKind>,
    #[serde(rename = "domain", skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ElicitationRequest {
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "schema")]
    pub schema: JsonValue,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AgentLoginPhase {
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(rename = "verifying")]
    Verifying,
    #[serde(rename = "signing_out")]
    SigningOut,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentLoginProgress {
    #[serde(rename = "phase")]
    pub phase: AgentLoginPhase,
    #[serde(rename = "terminalPaneId", skip_serializing_if = "Option::is_none")]
    pub terminal_pane_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentHarnessSwitch {
    #[serde(rename = "fromHarness")]
    pub from_harness: Id,
    #[serde(rename = "toHarness")]
    pub to_harness: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentSession {
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "fingerprint")]
    pub fingerprint: String,
    #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<Id>,
    #[serde(rename = "options")]
    pub options: Vec<ConfigOption>,
    #[serde(rename = "authMethods")]
    pub auth_methods: Vec<AuthMethod>,
    #[serde(rename = "operation", skip_serializing_if = "Option::is_none")]
    pub operation: Option<ConfigOperation>,
    #[serde(rename = "queue")]
    pub queue: Vec<QueuedPromptSummary>,
    #[serde(rename = "draft")]
    pub draft: bool,
    #[serde(rename = "activePromptId", skip_serializing_if = "Option::is_none")]
    pub active_prompt_id: Option<Id>,
    #[serde(rename = "silentSince", skip_serializing_if = "Option::is_none")]
    pub silent_since: Option<String>,
    #[serde(rename = "queuePaused", skip_serializing_if = "Option::is_none")]
    pub queue_paused: Option<bool>,
    #[serde(rename = "role")]
    pub role: AgentPaneRole,
    #[serde(rename = "harnessSwitch", skip_serializing_if = "Option::is_none")]
    pub harness_switch: Option<AgentHarnessSwitch>,
    #[serde(rename = "login", skip_serializing_if = "Option::is_none")]
    pub login: Option<AgentLoginProgress>,
    #[serde(rename = "reauthMethods", skip_serializing_if = "Option::is_none")]
    pub reauth_methods: Option<Vec<AuthMethod>>,
    #[serde(rename = "canSignOut", skip_serializing_if = "Option::is_none")]
    pub can_sign_out: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentCommand {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "description")]
    pub description: String,
    #[serde(rename = "inputHint", skip_serializing_if = "Option::is_none")]
    pub input_hint: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneCommandsListParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneCommandsListResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "items")]
    pub items: Vec<AgentCommand>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneCommandsChangedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
pub type SkillName = String;
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SkillScope {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "workspace")]
    Workspace,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Skill {
    #[serde(rename = "name")]
    pub name: SkillName,
    #[serde(rename = "scope")]
    pub scope: SkillScope,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "description", skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "allowedTools", skip_serializing_if = "Option::is_none")]
    pub allowed_tools: Option<String>,
    #[serde(rename = "revision", skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(rename = "problem", skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkillsListParams {
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkillsListResult {
    #[serde(rename = "items")]
    pub items: Vec<Skill>,
    #[serde(rename = "userDirectory")]
    pub user_directory: String,
    #[serde(rename = "workspaceDirectory", skip_serializing_if = "Option::is_none")]
    pub workspace_directory: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkillsReadParams {
    #[serde(rename = "name")]
    pub name: SkillName,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkillsReadResult {
    #[serde(rename = "skill")]
    pub skill: Skill,
    #[serde(rename = "content")]
    pub content: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkillsCreateParams {
    #[serde(rename = "name")]
    pub name: SkillName,
    #[serde(rename = "description")]
    pub description: String,
    #[serde(rename = "instructions", skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkillsUpdateParams {
    #[serde(rename = "name")]
    pub name: SkillName,
    #[serde(rename = "content")]
    pub content: String,
    #[serde(rename = "baseRevision")]
    pub base_revision: String,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkillsDeleteParams {
    #[serde(rename = "name")]
    pub name: SkillName,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkillMutationResult {
    #[serde(rename = "skill")]
    pub skill: Skill,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkillsDeleteResult {
    #[serde(rename = "name")]
    pub name: SkillName,
    #[serde(rename = "removed")]
    pub removed: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkillsChangedEvent {
    #[serde(rename = "scope")]
    pub scope: SkillScope,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProbeCapability {
    #[serde(rename = "method")]
    pub method: String,
    #[serde(rename = "result")]
    pub result: ProbeResult,
    #[serde(rename = "checkedAt")]
    pub checked_at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AuthMethod {
    #[serde(rename = "id")]
    pub id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "description", skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "terminal")]
    pub terminal: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HarnessInfo {
    #[serde(rename = "id")]
    pub id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "available")]
    pub available: bool,
    #[serde(rename = "installed", skip_serializing_if = "Option::is_none")]
    pub installed: Option<bool>,
    #[serde(rename = "version", skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(rename = "fingerprint", skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    #[serde(rename = "capabilities")]
    pub capabilities: Vec<ProbeCapability>,
    #[serde(rename = "options")]
    pub options: Vec<ConfigOption>,
    #[serde(rename = "authMethods")]
    pub auth_methods: Vec<AuthMethod>,
    #[serde(rename = "source", skip_serializing_if = "Option::is_none")]
    pub source: Option<HarnessSource>,
    #[serde(rename = "setupState", skip_serializing_if = "Option::is_none")]
    pub setup_state: Option<HarnessSetupState>,
    #[serde(rename = "setupReason", skip_serializing_if = "Option::is_none")]
    pub setup_reason: Option<HarnessSetupReason>,
    #[serde(rename = "lastReadyAtMs", skip_serializing_if = "Option::is_none")]
    pub last_ready_at_ms: Option<Decimal>,
    #[serde(rename = "package", skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    #[serde(rename = "packageLocked", skip_serializing_if = "Option::is_none")]
    pub package_locked: Option<bool>,
    #[serde(rename = "startsInTerminal", skip_serializing_if = "Option::is_none")]
    pub starts_in_terminal: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelRefusal {
    #[serde(rename = "reason")]
    pub reason: String,
    #[serde(rename = "observedAt")]
    pub observed_at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelInfo {
    #[serde(rename = "id")]
    pub id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "description", skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "observedRefusal", skip_serializing_if = "Option::is_none")]
    pub observed_refusal: Option<ModelRefusal>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ModelListSource {
    #[serde(rename = "not_probed")]
    NotProbed,
    #[serde(rename = "native_session")]
    NativeSession,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HarnessLaunch {
    #[serde(rename = "id")]
    pub id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "command")]
    pub command: String,
    #[serde(rename = "args")]
    pub args: Vec<String>,
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "environment", skip_serializing_if = "Option::is_none")]
    pub environment: Option<Vec<HarnessEnvironmentVariable>>,
}
pub type HarnessConfiguration = Vec<HarnessLaunch>;
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ToolLocation {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "line", skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ToolCall {
    #[serde(rename = "toolCallId")]
    pub tool_call_id: Id,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(rename = "status")]
    pub status: ToolStatus,
    #[serde(rename = "content", skip_serializing_if = "Option::is_none")]
    pub content: Option<JsonValue>,
    #[serde(rename = "locations")]
    pub locations: Vec<ToolLocation>,
    #[serde(rename = "rawInput", skip_serializing_if = "Option::is_none")]
    pub raw_input: Option<JsonValue>,
    #[serde(rename = "rawOutput", skip_serializing_if = "Option::is_none")]
    pub raw_output: Option<JsonValue>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlanEntry {
    #[serde(rename = "content")]
    pub content: String,
    #[serde(rename = "priority")]
    pub priority: PlanPriority,
    #[serde(rename = "status")]
    pub status: PlanStatus,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TokenUsage {
    #[serde(rename = "inputTokens", skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<Decimal>,
    #[serde(rename = "outputTokens", skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<Decimal>,
    #[serde(rename = "totalTokens")]
    pub total_tokens: Decimal,
    #[serde(rename = "contextSize", skip_serializing_if = "Option::is_none")]
    pub context_size: Option<Decimal>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TerminalOutput {
    #[serde(rename = "terminalId")]
    pub terminal_id: Id,
    #[serde(rename = "bytes")]
    pub bytes: ByteString,
    #[serde(rename = "offset")]
    pub offset: Decimal,
    #[serde(rename = "truncated")]
    pub truncated: bool,
    #[serde(rename = "exitCode", skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SubagentStatus {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "disconnected")]
    Disconnected,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SubagentRun {
    #[serde(rename = "subagentId")]
    pub subagent_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "task")]
    pub task: String,
    #[serde(rename = "status")]
    pub status: SubagentStatus,
    #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(rename = "startedAt", skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(rename = "finishedAt", skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
    #[serde(rename = "summary", skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TranscriptMessage {
    #[serde(rename = "localId")]
    pub local_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "seq")]
    pub seq: Decimal,
    #[serde(rename = "role")]
    pub role: TranscriptRole,
    #[serde(rename = "kind")]
    pub kind: TranscriptKind,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "complete")]
    pub complete: bool,
    #[serde(rename = "promptId", skip_serializing_if = "Option::is_none")]
    pub prompt_id: Option<Id>,
    #[serde(rename = "tool", skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolCall>,
    #[serde(rename = "terminal", skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalOutput>,
    #[serde(rename = "plan", skip_serializing_if = "Option::is_none")]
    pub plan: Option<Vec<PlanEntry>>,
    #[serde(rename = "usage", skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
    #[serde(rename = "agentMessage", skip_serializing_if = "Option::is_none")]
    pub agent_message: Option<AgentMessageSource>,
    #[serde(rename = "subagent", skip_serializing_if = "Option::is_none")]
    pub subagent: Option<SubagentRun>,
    #[serde(rename = "subagentId", skip_serializing_if = "Option::is_none")]
    pub subagent_id: Option<Id>,
    #[serde(rename = "attachments", skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<PromptAttachment>>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PromptAttachmentKind {
    #[serde(rename = "image")]
    Image,
    #[serde(rename = "audio")]
    Audio,
    #[serde(rename = "text")]
    Text,
    #[serde(rename = "file")]
    File,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PromptAttachment {
    #[serde(rename = "kind")]
    pub kind: PromptAttachmentKind,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "mimeType")]
    pub mime_type: String,
    #[serde(rename = "bytes")]
    pub bytes: Decimal,
    #[serde(rename = "attachmentId", skip_serializing_if = "Option::is_none")]
    pub attachment_id: Option<Id>,
    #[serde(rename = "data", skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    #[serde(rename = "path", skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(rename = "thumbnail", skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AttachmentRef {
    #[serde(rename = "attachmentId")]
    pub attachment_id: Id,
    #[serde(rename = "mimeType")]
    pub mime_type: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "bytes")]
    pub bytes: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PanePromptParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "origin", skip_serializing_if = "Option::is_none")]
    pub origin: Option<PromptOrigin>,
    #[serde(rename = "attachments", skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<PromptAttachment>>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PanePromptResult {
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "queued")]
    pub queued: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneQueueListParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "cursor", skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Id>,
    #[serde(rename = "limit", skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneQueueListResult {
    #[serde(rename = "items")]
    pub items: Vec<PromptItem>,
    #[serde(rename = "draft")]
    pub draft: bool,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<Id>,
    #[serde(rename = "paused", skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneQueueRemoveParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneQueueRemoveResult {
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "removed")]
    pub removed: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneCancelParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneCancelResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "promptId", skip_serializing_if = "Option::is_none")]
    pub prompt_id: Option<Id>,
    #[serde(rename = "cancelling")]
    pub cancelling: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PanePermissionAnswerParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "optionId")]
    pub option_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PanePermissionAnswerResult {
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "result")]
    pub result: PermissionResult,
    #[serde(rename = "optionId", skip_serializing_if = "Option::is_none")]
    pub option_id: Option<Id>,
    #[serde(rename = "by")]
    pub by: DecisionBy,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneElicitationAnswerParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "fields", skip_serializing_if = "Option::is_none")]
    pub fields: Option<JsonValue>,
    #[serde(rename = "cancel", skip_serializing_if = "Option::is_none")]
    pub cancel: Option<bool>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneElicitationAnswerResult {
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "result")]
    pub result: ElicitationResult,
    #[serde(rename = "by")]
    pub by: DecisionBy,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneConfigSetParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "configId")]
    pub config_id: Id,
    #[serde(rename = "value")]
    pub value: ConfigValue,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneConfigSetResult {
    #[serde(rename = "applied")]
    pub applied: bool,
    #[serde(rename = "effective")]
    pub effective: ConfigValue,
    #[serde(rename = "sessionPreserved")]
    pub session_preserved: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneSessionResetParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneSessionResetResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneHarnessSwitchParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(rename = "effort", skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(
        rename = "acknowledgedPackage",
        skip_serializing_if = "Option::is_none"
    )]
    pub acknowledged_package: Option<String>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneHarnessSwitchResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "fromHarness")]
    pub from_harness: Id,
    #[serde(rename = "toHarness")]
    pub to_harness: Id,
    #[serde(rename = "newSessionId")]
    pub new_session_id: Id,
    #[serde(rename = "markerSeq")]
    pub marker_seq: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneHarnessSwitchStartedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "fromHarness")]
    pub from_harness: Id,
    #[serde(rename = "toHarness")]
    pub to_harness: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneHarnessSwitchDoneEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "fromHarness")]
    pub from_harness: Id,
    #[serde(rename = "toHarness")]
    pub to_harness: Id,
    #[serde(rename = "newSessionId")]
    pub new_session_id: Id,
    #[serde(rename = "markerSeq")]
    pub marker_seq: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneHarnessSwitchFailedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "fromHarness")]
    pub from_harness: Id,
    #[serde(rename = "toHarness")]
    pub to_harness: Id,
    #[serde(rename = "reason")]
    pub reason: String,
    #[serde(rename = "restored")]
    pub restored: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneAuthStartParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "authMethodId", skip_serializing_if = "Option::is_none")]
    pub auth_method_id: Option<Id>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneAuthStartResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "terminalPaneId", skip_serializing_if = "Option::is_none")]
    pub terminal_pane_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneAuthCancelParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneAuthCancelResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneAuthLogoutParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneAuthLogoutResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneTranscriptParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "before", skip_serializing_if = "Option::is_none")]
    pub before: Option<Decimal>,
    #[serde(rename = "limit", skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneTranscriptResult {
    #[serde(rename = "items")]
    pub items: Vec<TranscriptMessage>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<Decimal>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneDraftParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "active")]
    pub active: bool,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneDraftResult {
    #[serde(rename = "active")]
    pub active: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HarnessListParams {
    #[serde(rename = "cursor", skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Id>,
    #[serde(rename = "limit", skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(rename = "rescan", skip_serializing_if = "Option::is_none")]
    pub rescan: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HarnessListResult {
    #[serde(rename = "items")]
    pub items: Vec<HarnessInfo>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<Id>,
    #[serde(rename = "environmentIssue", skip_serializing_if = "Option::is_none")]
    pub environment_issue: Option<HarnessEnvironmentIssue>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HarnessCustomListParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HarnessCustomListResult {
    #[serde(rename = "items")]
    pub items: Vec<HarnessLaunch>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HarnessCustomCreateParams {
    #[serde(rename = "harness")]
    pub harness: HarnessLaunch,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HarnessCustomUpdateParams {
    #[serde(rename = "harness")]
    pub harness: HarnessLaunch,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HarnessCustomMutationResult {
    #[serde(rename = "harness")]
    pub harness: HarnessLaunch,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HarnessCustomRemoveParams {
    #[serde(rename = "harnessId")]
    pub harness_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HarnessCustomRemoveResult {
    #[serde(rename = "harnessId")]
    pub harness_id: Id,
    #[serde(rename = "removed")]
    pub removed: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelListParams {
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
    #[serde(rename = "cursor", skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Id>,
    #[serde(rename = "limit", skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelListResult {
    #[serde(rename = "items")]
    pub items: Vec<ModelInfo>,
    #[serde(rename = "options")]
    pub options: Vec<ConfigOption>,
    #[serde(rename = "source")]
    pub source: ModelListSource,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneSessionResetEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneSessionStartedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "sessionId")]
    pub session_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "options")]
    pub options: Vec<ConfigOption>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneTurnEndedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "stopReason")]
    pub stop_reason: TurnStopReason,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneQueuedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "n")]
    pub n: u32,
    #[serde(rename = "promptIds")]
    pub prompt_ids: Vec<Id>,
    #[serde(rename = "draft")]
    pub draft: bool,
    #[serde(rename = "agentMessage", skip_serializing_if = "Option::is_none")]
    pub agent_message: Option<AgentMessageSource>,
    #[serde(rename = "paneName", skip_serializing_if = "Option::is_none")]
    pub pane_name: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PanePermissionRequestedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "detail")]
    pub detail: String,
    #[serde(rename = "presentation", skip_serializing_if = "Option::is_none")]
    pub presentation: Option<PermissionPresentation>,
    #[serde(rename = "options")]
    pub options: Vec<PermissionOption>,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub kind: Option<PermissionRequestKind>,
    #[serde(rename = "domain", skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PanePermissionAnsweredEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "result")]
    pub result: PermissionResult,
    #[serde(rename = "optionId", skip_serializing_if = "Option::is_none")]
    pub option_id: Option<Id>,
    #[serde(rename = "by")]
    pub by: DecisionBy,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneElicitationRequestedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "schema")]
    pub schema: JsonValue,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneElicitationAnsweredEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "result")]
    pub result: ElicitationResult,
    #[serde(rename = "by")]
    pub by: DecisionBy,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneConfigChangingEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "configId")]
    pub config_id: Id,
    #[serde(rename = "value")]
    pub value: ConfigValue,
    #[serde(rename = "operationId")]
    pub operation_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneConfigChangedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "configId")]
    pub config_id: Id,
    #[serde(rename = "value")]
    pub value: ConfigValue,
    #[serde(rename = "options")]
    pub options: Vec<ConfigOption>,
    #[serde(rename = "sessionPreserved")]
    pub session_preserved: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneConfigFailedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "configId")]
    pub config_id: Id,
    #[serde(rename = "value")]
    pub value: ConfigValue,
    #[serde(rename = "reason")]
    pub reason: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneSessionLostEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "reason")]
    pub reason: String,
    #[serde(rename = "recovery")]
    pub recovery: SessionRecovery,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneNeedsLoginEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "authMethods")]
    pub auth_methods: Vec<AuthMethod>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneAuthFinishedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "ok")]
    pub ok: bool,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AgentMessageUpdateKind {
    #[serde(rename = "agent_message_chunk")]
    AgentMessageChunk,
    #[serde(rename = "system_message")]
    SystemMessage,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentMessageUpdate {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "kind")]
    pub kind: AgentMessageUpdateKind,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "seq")]
    pub seq: Decimal,
    #[serde(rename = "localId")]
    pub local_id: Id,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "complete")]
    pub complete: bool,
    #[serde(rename = "subagentId", skip_serializing_if = "Option::is_none")]
    pub subagent_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AgentThoughtUpdateKind {
    #[serde(rename = "agent_thought_chunk")]
    AgentThoughtChunk,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentThoughtUpdate {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "kind")]
    pub kind: AgentThoughtUpdateKind,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "seq")]
    pub seq: Decimal,
    #[serde(rename = "localId")]
    pub local_id: Id,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "complete")]
    pub complete: bool,
    #[serde(rename = "subagentId", skip_serializing_if = "Option::is_none")]
    pub subagent_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ToolCallUpdateKind {
    #[serde(rename = "tool_call")]
    ToolCall,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ToolCallUpdate {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "kind")]
    pub kind: ToolCallUpdateKind,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "seq")]
    pub seq: Decimal,
    #[serde(rename = "localId")]
    pub local_id: Id,
    #[serde(rename = "tool")]
    pub tool: ToolCall,
    #[serde(rename = "subagentId", skip_serializing_if = "Option::is_none")]
    pub subagent_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ToolProgressUpdateKind {
    #[serde(rename = "tool_call_update")]
    ToolCallUpdate,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ToolProgressUpdate {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "kind")]
    pub kind: ToolProgressUpdateKind,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "seq")]
    pub seq: Decimal,
    #[serde(rename = "localId")]
    pub local_id: Id,
    #[serde(rename = "tool")]
    pub tool: ToolCall,
    #[serde(rename = "subagentId", skip_serializing_if = "Option::is_none")]
    pub subagent_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PlanUpdateKind {
    #[serde(rename = "plan")]
    Plan,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlanUpdate {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "kind")]
    pub kind: PlanUpdateKind,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "seq")]
    pub seq: Decimal,
    #[serde(rename = "localId")]
    pub local_id: Id,
    #[serde(rename = "entries")]
    pub entries: Vec<PlanEntry>,
    #[serde(rename = "subagentId", skip_serializing_if = "Option::is_none")]
    pub subagent_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SubagentUpdateKind {
    #[serde(rename = "subagent")]
    Subagent,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SubagentUpdate {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "kind")]
    pub kind: SubagentUpdateKind,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "seq")]
    pub seq: Decimal,
    #[serde(rename = "localId")]
    pub local_id: Id,
    #[serde(rename = "subagent")]
    pub subagent: SubagentRun,
    #[serde(rename = "subagentId", skip_serializing_if = "Option::is_none")]
    pub subagent_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum UsageUpdateKind {
    #[serde(rename = "usage")]
    Usage,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageUpdate {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "kind")]
    pub kind: UsageUpdateKind,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "seq")]
    pub seq: Decimal,
    #[serde(rename = "localId")]
    pub local_id: Id,
    #[serde(rename = "usage")]
    pub usage: TokenUsage,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TerminalOutputUpdateKind {
    #[serde(rename = "terminal_output")]
    TerminalOutput,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TerminalOutputUpdate {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "kind")]
    pub kind: TerminalOutputUpdateKind,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "seq")]
    pub seq: Decimal,
    #[serde(rename = "localId")]
    pub local_id: Id,
    #[serde(rename = "terminalId")]
    pub terminal_id: Id,
    #[serde(rename = "bytes")]
    pub bytes: ByteString,
    #[serde(rename = "offset")]
    pub offset: Decimal,
    #[serde(rename = "truncated")]
    pub truncated: bool,
    #[serde(rename = "exitCode", skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ConfigOptionUpdateKind {
    #[serde(rename = "config_option_update")]
    ConfigOptionUpdate,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ConfigOptionUpdate {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "kind")]
    pub kind: ConfigOptionUpdateKind,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "seq")]
    pub seq: Decimal,
    #[serde(rename = "localId")]
    pub local_id: Id,
    #[serde(rename = "options")]
    pub options: Vec<ConfigOption>,
    #[serde(rename = "text", skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum PaneUpdateEvent {
    V0(AgentMessageUpdate),
    V1(AgentThoughtUpdate),
    V2(ToolCallUpdate),
    V3(ToolProgressUpdate),
    V4(PlanUpdate),
    V5(UsageUpdate),
    V6(TerminalOutputUpdate),
    V7(ConfigOptionUpdate),
    V8(SubagentUpdate),
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AttentionItem {
    #[serde(rename = "attentionId")]
    pub attention_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "requestId", skip_serializing_if = "Option::is_none")]
    pub request_id: Option<Id>,
    #[serde(rename = "message")]
    pub message: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AttentionChangedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "count")]
    pub count: u32,
    #[serde(rename = "items")]
    pub items: Vec<AttentionItem>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TurnStopReason {
    #[serde(rename = "end_turn")]
    EndTurn,
    #[serde(rename = "max_tokens")]
    MaxTokens,
    #[serde(rename = "max_turn_requests")]
    MaxTurnRequests,
    #[serde(rename = "refusal")]
    Refusal,
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "error")]
    Error,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QueuedPromptSummary {
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "origin")]
    pub origin: PromptOrigin,
    #[serde(rename = "status")]
    pub status: PromptStatus,
    #[serde(rename = "queuedAt")]
    pub queued_at: String,
    #[serde(rename = "generation", skip_serializing_if = "Option::is_none")]
    pub generation: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneQueueResumeParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneQueueResumeResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "paused")]
    pub paused: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneQueueStateEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "paused")]
    pub paused: bool,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TaskState {
    #[serde(rename = "todo")]
    Todo,
    #[serde(rename = "in_progress")]
    InProgress,
    #[serde(rename = "in_review")]
    InReview,
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "cancelled")]
    Cancelled,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TaskPriority {
    #[serde(rename = "urgent")]
    Urgent,
    #[serde(rename = "high")]
    High,
    #[serde(rename = "medium")]
    Medium,
    #[serde(rename = "low")]
    Low,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SubitemState {
    #[serde(rename = "open")]
    Open,
    #[serde(rename = "done")]
    Done,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum AttemptResult {
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "returned")]
    Returned,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "cancelled")]
    Cancelled,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum BlockingKind {
    #[serde(rename = "dependency")]
    Dependency,
    #[serde(rename = "missing_information")]
    MissingInformation,
    #[serde(rename = "external_error")]
    ExternalError,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TaskCheckState {
    #[serde(rename = "unknown")]
    Unknown,
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "green")]
    Green,
    #[serde(rename = "red")]
    Red,
    #[serde(rename = "conflict")]
    Conflict,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TaskReviewState {
    #[serde(rename = "none")]
    None,
    #[serde(rename = "awaiting_person")]
    AwaitingPerson,
    #[serde(rename = "changes_requested")]
    ChangesRequested,
    #[serde(rename = "approved")]
    Approved,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TaskReviewBadge {
    #[serde(rename = "system_turn")]
    SystemTurn,
    #[serde(rename = "your_turn")]
    YourTurn,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum LoopStopWhen {
    #[serde(rename = "round_limit")]
    RoundLimit,
    #[serde(rename = "three_empty")]
    ThreeEmpty,
    #[serde(rename = "explicit_off")]
    ExplicitOff,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum DriftLabel {
    #[serde(rename = "equivalent")]
    Equivalent,
    #[serde(rename = "style")]
    Style,
    #[serde(rename = "algorithm")]
    Algorithm,
    #[serde(rename = "input_gating")]
    InputGating,
    #[serde(rename = "silent_fallback")]
    SilentFallback,
    #[serde(rename = "error_handling")]
    ErrorHandling,
    #[serde(rename = "return_shape")]
    ReturnShape,
    #[serde(rename = "external_effects")]
    ExternalEffects,
    #[serde(rename = "extra_edits")]
    ExtraEdits,
    #[serde(rename = "incomplete")]
    Incomplete,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskExecutor {
    #[serde(rename = "workspaceDefault")]
    pub workspace_default: bool,
    #[serde(rename = "harness", skip_serializing_if = "Option::is_none")]
    pub harness: Option<Id>,
    #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(rename = "effort", skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(rename = "permissionMode", skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskWorktree {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "branch")]
    pub branch: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskPullRequest {
    #[serde(rename = "url")]
    pub url: String,
    #[serde(rename = "checkState")]
    pub check_state: TaskCheckState,
    #[serde(rename = "reviewState")]
    pub review_state: TaskReviewState,
    #[serde(rename = "head", skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Blocking {
    #[serde(rename = "kind")]
    pub kind: BlockingKind,
    #[serde(rename = "reason")]
    pub reason: String,
    #[serde(rename = "dependencyTaskId", skip_serializing_if = "Option::is_none")]
    pub dependency_task_id: Option<Id>,
    #[serde(rename = "retryCount", skip_serializing_if = "Option::is_none")]
    pub retry_count: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Subitem {
    #[serde(rename = "subitemId")]
    pub subitem_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "agent", skip_serializing_if = "Option::is_none")]
    pub agent: Option<Id>,
    #[serde(rename = "instructions", skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(rename = "state")]
    pub state: SubitemState,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Comment {
    #[serde(rename = "commentId")]
    pub comment_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "author")]
    pub author: String,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "at")]
    pub at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Attempt {
    #[serde(rename = "n")]
    pub n: u32,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "model")]
    pub model: String,
    #[serde(rename = "start")]
    pub start: String,
    #[serde(rename = "end", skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    #[serde(rename = "result", skip_serializing_if = "Option::is_none")]
    pub result: Option<AttemptResult>,
    #[serde(rename = "summary", skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskMove {
    #[serde(rename = "actor")]
    pub actor: String,
    #[serde(rename = "from")]
    pub from: TaskState,
    #[serde(rename = "to")]
    pub to: TaskState,
    #[serde(rename = "reason")]
    pub reason: String,
    #[serde(rename = "at")]
    pub at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ContractChange {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "label")]
    pub label: DriftLabel,
    #[serde(rename = "contractRef")]
    pub contract_ref: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OutOfScopeEdit {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "reason")]
    pub reason: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LoopConfig {
    #[serde(rename = "prompt")]
    pub prompt: String,
    #[serde(rename = "interval")]
    pub interval: u32,
    #[serde(rename = "maxRounds")]
    pub max_rounds: u32,
    #[serde(rename = "stopWhen")]
    pub stop_when: LoopStopWhen,
    #[serde(rename = "enabled")]
    pub enabled: bool,
    #[serde(rename = "rounds", skip_serializing_if = "Option::is_none")]
    pub rounds: Option<u32>,
    #[serde(rename = "emptyResults", skip_serializing_if = "Option::is_none")]
    pub empty_results: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Task {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "description")]
    pub description: String,
    #[serde(rename = "howToVerify", skip_serializing_if = "Option::is_none")]
    pub how_to_verify: Option<String>,
    #[serde(rename = "mustNotChange")]
    pub must_not_change: String,
    #[serde(rename = "state")]
    pub state: TaskState,
    #[serde(rename = "priority")]
    pub priority: TaskPriority,
    #[serde(rename = "plannedOwner", skip_serializing_if = "Option::is_none")]
    pub planned_owner: Option<Id>,
    #[serde(rename = "ownerPaneId", skip_serializing_if = "Option::is_none")]
    pub owner_pane_id: Option<Id>,
    #[serde(rename = "executor", skip_serializing_if = "Option::is_none")]
    pub executor: Option<TaskExecutor>,
    #[serde(rename = "dependencies")]
    pub dependencies: Vec<String>,
    #[serde(rename = "worktree", skip_serializing_if = "Option::is_none")]
    pub worktree: Option<TaskWorktree>,
    #[serde(rename = "inWorkspace", skip_serializing_if = "Option::is_none")]
    pub in_workspace: Option<bool>,
    #[serde(rename = "currentAttempt")]
    pub current_attempt: u32,
    #[serde(rename = "blocking", skip_serializing_if = "Option::is_none")]
    pub blocking: Option<Blocking>,
    #[serde(rename = "pr", skip_serializing_if = "Option::is_none")]
    pub pr: Option<TaskPullRequest>,
    #[serde(rename = "prContract")]
    pub pr_contract: bool,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "createdBy")]
    pub created_by: String,
    #[serde(rename = "version")]
    pub version: u32,
    #[serde(rename = "phrase")]
    pub phrase: String,
    #[serde(rename = "raceId", skip_serializing_if = "Option::is_none")]
    pub race_id: Option<Id>,
    #[serde(rename = "reviewBadge", skip_serializing_if = "Option::is_none")]
    pub review_badge: Option<TaskReviewBadge>,
    #[serde(rename = "summary", skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(rename = "contractChanges", skip_serializing_if = "Option::is_none")]
    pub contract_changes: Option<Vec<ContractChange>>,
    #[serde(rename = "outOfScopeEdits", skip_serializing_if = "Option::is_none")]
    pub out_of_scope_edits: Option<Vec<OutOfScopeEdit>>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskCreateParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "description", skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "howToVerify", skip_serializing_if = "Option::is_none")]
    pub how_to_verify: Option<String>,
    #[serde(rename = "mustNotChange")]
    pub must_not_change: String,
    #[serde(rename = "executor", skip_serializing_if = "Option::is_none")]
    pub executor: Option<TaskExecutor>,
    #[serde(rename = "priority", skip_serializing_if = "Option::is_none")]
    pub priority: Option<TaskPriority>,
    #[serde(rename = "createWorktree", skip_serializing_if = "Option::is_none")]
    pub create_worktree: Option<bool>,
    #[serde(rename = "permissionMode", skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<Id>,
    #[serde(rename = "dependencies", skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<Vec<String>>,
    #[serde(rename = "dispatch", skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<bool>,
    #[serde(rename = "raceId", skip_serializing_if = "Option::is_none")]
    pub race_id: Option<Id>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskCreateResult {
    #[serde(rename = "task")]
    pub task: Task,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskNextParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "sessionGeneration")]
    pub session_generation: u32,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskNextResult {
    #[serde(rename = "task", skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    #[serde(rename = "empty")]
    pub empty: bool,
    #[serde(rename = "willRestartSession")]
    pub will_restart_session: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskShowParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskShowResult {
    #[serde(rename = "task")]
    pub task: Task,
    #[serde(rename = "subitems")]
    pub subitems: Vec<Subitem>,
    #[serde(rename = "comments")]
    pub comments: Vec<Comment>,
    #[serde(rename = "attempts")]
    pub attempts: Vec<Attempt>,
    #[serde(rename = "history")]
    pub history: Vec<TaskMove>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskListParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "state", skip_serializing_if = "Option::is_none")]
    pub state: Option<TaskState>,
    #[serde(rename = "limit")]
    pub limit: u32,
    #[serde(rename = "cursor", skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskListResult {
    #[serde(rename = "items")]
    pub items: Vec<Task>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskCommentsParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "before", skip_serializing_if = "Option::is_none")]
    pub before: Option<Id>,
    #[serde(rename = "limit")]
    pub limit: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskCommentsResult {
    #[serde(rename = "items")]
    pub items: Vec<Comment>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskUpdateParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "version")]
    pub version: u32,
    #[serde(rename = "title", skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(rename = "description", skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "howToVerify", skip_serializing_if = "Option::is_none")]
    pub how_to_verify: Option<String>,
    #[serde(rename = "mustNotChange", skip_serializing_if = "Option::is_none")]
    pub must_not_change: Option<String>,
    #[serde(rename = "priority", skip_serializing_if = "Option::is_none")]
    pub priority: Option<TaskPriority>,
    #[serde(rename = "dependencies", skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<Vec<String>>,
    #[serde(rename = "plannedOwner", skip_serializing_if = "Option::is_none")]
    pub planned_owner: Option<Id>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskUpdateResult {
    #[serde(rename = "task")]
    pub task: Task,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskCommentParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
    #[serde(rename = "sessionGeneration", skip_serializing_if = "Option::is_none")]
    pub session_generation: Option<u32>,
    #[serde(rename = "attempt", skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskCommentResult {
    #[serde(rename = "comment")]
    pub comment: Comment,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskSubitemAddParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "agent", skip_serializing_if = "Option::is_none")]
    pub agent: Option<Id>,
    #[serde(rename = "instructions", skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
    #[serde(rename = "sessionGeneration", skip_serializing_if = "Option::is_none")]
    pub session_generation: Option<u32>,
    #[serde(rename = "attempt", skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskSubitemAddResult {
    #[serde(rename = "subitem")]
    pub subitem: Subitem,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskSubitemDoneParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "subitemId")]
    pub subitem_id: Id,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
    #[serde(rename = "sessionGeneration", skip_serializing_if = "Option::is_none")]
    pub session_generation: Option<u32>,
    #[serde(rename = "attempt", skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskSubitemDoneResult {
    #[serde(rename = "subitem")]
    pub subitem: Subitem,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskBlockParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "kind")]
    pub kind: BlockingKind,
    #[serde(rename = "reason")]
    pub reason: String,
    #[serde(rename = "dependencyTaskId", skip_serializing_if = "Option::is_none")]
    pub dependency_task_id: Option<Id>,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
    #[serde(rename = "sessionGeneration", skip_serializing_if = "Option::is_none")]
    pub session_generation: Option<u32>,
    #[serde(rename = "attempt", skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskBlockResult {
    #[serde(rename = "task")]
    pub task: Task,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskReleaseParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
    #[serde(rename = "sessionGeneration", skip_serializing_if = "Option::is_none")]
    pub session_generation: Option<u32>,
    #[serde(rename = "attempt", skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskReleaseResult {
    #[serde(rename = "task")]
    pub task: Task,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskRequestReviewParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
    #[serde(rename = "sessionGeneration", skip_serializing_if = "Option::is_none")]
    pub session_generation: Option<u32>,
    #[serde(rename = "attempt", skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskRequestReviewResult {
    #[serde(rename = "task")]
    pub task: Task,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskCompleteParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "summary")]
    pub summary: String,
    #[serde(rename = "contractChanges")]
    pub contract_changes: Vec<ContractChange>,
    #[serde(rename = "outOfScopeEdits")]
    pub out_of_scope_edits: Vec<OutOfScopeEdit>,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
    #[serde(rename = "sessionGeneration", skip_serializing_if = "Option::is_none")]
    pub session_generation: Option<u32>,
    #[serde(rename = "attempt", skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskCompleteResult {
    #[serde(rename = "task")]
    pub task: Task,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskDispatchParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "preset")]
    pub preset: TaskExecutor,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskDispatchResult {
    #[serde(rename = "task")]
    pub task: Task,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "attempt")]
    pub attempt: u32,
    #[serde(rename = "resumed")]
    pub resumed: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskUnblockParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskUnblockResult {
    #[serde(rename = "task")]
    pub task: Task,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskMoveParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "state")]
    pub state: TaskState,
    #[serde(rename = "reason")]
    pub reason: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskMoveResult {
    #[serde(rename = "task")]
    pub task: Task,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskWorktreeCleanParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskWorktreeCleanResult {
    #[serde(rename = "cleaned")]
    pub cleaned: bool,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LoopSetParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "prompt")]
    pub prompt: String,
    #[serde(rename = "interval")]
    pub interval: u32,
    #[serde(rename = "maxRounds")]
    pub max_rounds: u32,
    #[serde(rename = "stopWhen")]
    pub stop_when: LoopStopWhen,
    #[serde(rename = "enabled")]
    pub enabled: bool,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LoopSetResult {
    #[serde(rename = "config")]
    pub config: LoopConfig,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskCreatedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "task")]
    pub task: Task,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskMovedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "actor")]
    pub actor: String,
    #[serde(rename = "from")]
    pub from: TaskState,
    #[serde(rename = "to")]
    pub to: TaskState,
    #[serde(rename = "reason")]
    pub reason: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskClaimedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "attempt")]
    pub attempt: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskReleasedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "reason")]
    pub reason: String,
    #[serde(rename = "attempt")]
    pub attempt: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskCommentedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "comment")]
    pub comment: Comment,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskSubitemChangedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "subitem")]
    pub subitem: Subitem,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskBlockedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "kind")]
    pub kind: BlockingKind,
    #[serde(rename = "reason")]
    pub reason: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskUnblockedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "reason")]
    pub reason: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskPhraseChangedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "phrase")]
    pub phrase: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskUpdatedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "version")]
    pub version: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TaskAttentionEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "n")]
    pub n: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LoopTickEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "round")]
    pub round: u32,
    #[serde(rename = "of")]
    pub of: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LoopStoppedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "reason")]
    pub reason: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneRoleSetParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "role")]
    pub role: AgentPaneRole,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneRoleSetResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "role")]
    pub role: AgentPaneRole,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ProjectTrust {
    #[serde(rename = "undecided")]
    Undecided,
    #[serde(rename = "restricted")]
    Restricted,
    #[serde(rename = "trusted")]
    Trusted,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ProjectTrustChoice {
    #[serde(rename = "restricted")]
    Restricted,
    #[serde(rename = "trusted")]
    Trusted,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectTrustEntry {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "trust")]
    pub trust: ProjectTrust,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectTrustSetParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "trust")]
    pub trust: ProjectTrustChoice,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectTrustSetResult {
    #[serde(rename = "workspaceIds")]
    pub workspace_ids: Vec<Id>,
    #[serde(rename = "trust")]
    pub trust: ProjectTrust,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectTrustChangedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceIds")]
    pub workspace_ids: Vec<Id>,
    #[serde(rename = "trust")]
    pub trust: ProjectTrust,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum UsageProvider {
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "cursor")]
    Cursor,
    #[serde(rename = "opencode")]
    Opencode,
    #[serde(rename = "antigravity")]
    Antigravity,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum UsageState {
    #[serde(rename = "ok")]
    Ok,
    #[serde(rename = "stale")]
    Stale,
    #[serde(rename = "login_needed")]
    LoginNeeded,
    #[serde(rename = "no_access")]
    NoAccess,
    #[serde(rename = "unavailable")]
    Unavailable,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum UsageUnavailableReason {
    #[serde(rename = "not_checked")]
    NotChecked,
    #[serde(rename = "no_data")]
    NoData,
    #[serde(rename = "tool_not_found")]
    ToolNotFound,
    #[serde(rename = "app_server_failed")]
    AppServerFailed,
    #[serde(rename = "invalid_response")]
    InvalidResponse,
    #[serde(rename = "rate_limited")]
    RateLimited,
    #[serde(rename = "network_error")]
    NetworkError,
    #[serde(rename = "login_needed")]
    LoginNeeded,
    #[serde(rename = "no_access")]
    NoAccess,
    #[serde(rename = "source_failed")]
    SourceFailed,
    #[serde(rename = "plan_expired")]
    PlanExpired,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum UsageSource {
    #[serde(rename = "claude_cli_usage")]
    ClaudeCliUsage,
    #[serde(rename = "claude_oauth_endpoint")]
    ClaudeOauthEndpoint,
    #[serde(rename = "claude_desktop_cache")]
    ClaudeDesktopCache,
    #[serde(rename = "claude_web")]
    ClaudeWeb,
    #[serde(rename = "codex_app_server")]
    CodexAppServer,
    #[serde(rename = "codex_account_endpoint")]
    CodexAccountEndpoint,
    #[serde(rename = "codex_access_token")]
    CodexAccessToken,
    #[serde(rename = "cursor_current_period")]
    CursorCurrentPeriod,
    #[serde(rename = "cursor_app_login")]
    CursorAppLogin,
    #[serde(rename = "cursor_cli_login")]
    CursorCliLogin,
    #[serde(rename = "cursor_browser_cookies")]
    CursorBrowserCookies,
    #[serde(rename = "opencode_go_allowance")]
    OpencodeGoAllowance,
    #[serde(rename = "opencode_zai_plan")]
    OpencodeZaiPlan,
    #[serde(rename = "opencode_local_history")]
    OpencodeLocalHistory,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageWindow {
    #[serde(rename = "used")]
    pub used: f64,
    #[serde(rename = "resetsAt")]
    pub resets_at: String,
    #[serde(rename = "label")]
    pub label: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageActivity {
    #[serde(rename = "label")]
    pub label: String,
    #[serde(rename = "tokens")]
    pub tokens: i64,
    #[serde(rename = "costUsd", skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageReading {
    #[serde(rename = "provider")]
    pub provider: UsageProvider,
    #[serde(rename = "state")]
    pub state: UsageState,
    #[serde(rename = "unavailableReason", skip_serializing_if = "Option::is_none")]
    pub unavailable_reason: Option<UsageUnavailableReason>,
    #[serde(rename = "primary", skip_serializing_if = "Option::is_none")]
    pub primary: Option<UsageWindow>,
    #[serde(rename = "secondary", skip_serializing_if = "Option::is_none")]
    pub secondary: Option<UsageWindow>,
    #[serde(rename = "activity", skip_serializing_if = "Option::is_none")]
    pub activity: Option<UsageActivity>,
    #[serde(rename = "source")]
    pub source: UsageSource,
    #[serde(rename = "fetchedAt")]
    pub fetched_at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageListParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageListResult {
    #[serde(rename = "providers")]
    pub providers: Vec<UsageReading>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageRefreshParams {
    #[serde(rename = "provider", skip_serializing_if = "Option::is_none")]
    pub provider: Option<UsageProvider>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageRefreshResult {
    #[serde(rename = "providers")]
    pub providers: Vec<UsageReading>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageChangedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "provider")]
    pub provider: UsageProvider,
    #[serde(rename = "state")]
    pub state: UsageState,
    #[serde(rename = "unavailableReason", skip_serializing_if = "Option::is_none")]
    pub unavailable_reason: Option<UsageUnavailableReason>,
    #[serde(rename = "primary", skip_serializing_if = "Option::is_none")]
    pub primary: Option<UsageWindow>,
    #[serde(rename = "secondary", skip_serializing_if = "Option::is_none")]
    pub secondary: Option<UsageWindow>,
    #[serde(rename = "activity", skip_serializing_if = "Option::is_none")]
    pub activity: Option<UsageActivity>,
    #[serde(rename = "source")]
    pub source: UsageSource,
    #[serde(rename = "fetchedAt")]
    pub fetched_at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum EditorLanguage {
    #[serde(rename = "plain_text")]
    PlainText,
    #[serde(rename = "rust")]
    Rust,
    #[serde(rename = "swift")]
    Swift,
    #[serde(rename = "typescript")]
    Typescript,
    #[serde(rename = "python")]
    Python,
    #[serde(rename = "json")]
    Json,
    #[serde(rename = "markdown")]
    Markdown,
    #[serde(rename = "shell")]
    Shell,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum EditorContentSource {
    #[serde(rename = "buffer")]
    Buffer,
    #[serde(rename = "disk")]
    Disk,
    #[serde(rename = "draft")]
    Draft,
    #[serde(rename = "history")]
    History,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum EditorSaveFailure {
    #[serde(rename = "missing")]
    Missing,
    #[serde(rename = "denied")]
    Denied,
    #[serde(rename = "full")]
    Full,
    #[serde(rename = "other")]
    Other,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum FileSearchScope {
    #[serde(rename = "content")]
    Content,
    #[serde(rename = "path")]
    Path,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum HighlightKind {
    #[serde(rename = "keyword")]
    Keyword,
    #[serde(rename = "string")]
    String,
    #[serde(rename = "comment")]
    Comment,
    #[serde(rename = "number")]
    Number,
    #[serde(rename = "type")]
    Type,
    #[serde(rename = "function")]
    Function,
    #[serde(rename = "property")]
    Property,
    #[serde(rename = "operator")]
    Operator,
    #[serde(rename = "punctuation")]
    Punctuation,
    #[serde(rename = "constant")]
    Constant,
    #[serde(rename = "variable")]
    Variable,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum DiagnosticSeverity {
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "warning")]
    Warning,
    #[serde(rename = "information")]
    Information,
    #[serde(rename = "hint")]
    Hint,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum FileSymbolKind {
    #[serde(rename = "function")]
    Function,
    #[serde(rename = "type")]
    Type,
    #[serde(rename = "method")]
    Method,
    #[serde(rename = "property")]
    Property,
    #[serde(rename = "variable")]
    Variable,
    #[serde(rename = "module")]
    Module,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum DiffLineKind {
    #[serde(rename = "context")]
    Context,
    #[serde(rename = "added")]
    Added,
    #[serde(rename = "removed")]
    Removed,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum LspState {
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "restarting")]
    Restarting,
    #[serde(rename = "unavailable")]
    Unavailable,
    #[serde(rename = "restricted")]
    Restricted,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TextPosition {
    #[serde(rename = "line")]
    pub line: u32,
    #[serde(rename = "column")]
    pub column: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TextRange {
    #[serde(rename = "start")]
    pub start: TextPosition,
    #[serde(rename = "end")]
    pub end: TextPosition,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TextEdit {
    #[serde(rename = "range")]
    pub range: TextRange,
    #[serde(rename = "text")]
    pub text: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HighlightSpan {
    #[serde(rename = "startColumn")]
    pub start_column: u32,
    #[serde(rename = "endColumn")]
    pub end_column: u32,
    #[serde(rename = "kind")]
    pub kind: HighlightKind,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditorLine {
    #[serde(rename = "line")]
    pub line: u32,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "highlights")]
    pub highlights: Vec<HighlightSpan>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileAuthor {
    #[serde(rename = "actor")]
    pub actor: Actor,
    #[serde(rename = "name")]
    pub name: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileDocument {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "language")]
    pub language: EditorLanguage,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "diskRevision")]
    pub disk_revision: Decimal,
    #[serde(rename = "lineCount")]
    pub line_count: u32,
    #[serde(rename = "byteCount")]
    pub byte_count: Decimal,
    #[serde(rename = "dirty")]
    pub dirty: bool,
    #[serde(rename = "conflicted")]
    pub conflicted: bool,
    #[serde(rename = "watching")]
    pub watching: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileOpenParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "line", skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(rename = "column", skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    #[serde(rename = "preview", skip_serializing_if = "Option::is_none")]
    pub preview: Option<bool>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileOpenResult {
    #[serde(rename = "file")]
    pub file: FileDocument,
    #[serde(rename = "pane")]
    pub pane: Pane,
    #[serde(rename = "viewport")]
    pub viewport: FileReadResult,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileReadParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision", skip_serializing_if = "Option::is_none")]
    pub revision: Option<Decimal>,
    #[serde(rename = "source", skip_serializing_if = "Option::is_none")]
    pub source: Option<EditorContentSource>,
    #[serde(rename = "versionId", skip_serializing_if = "Option::is_none")]
    pub version_id: Option<Id>,
    #[serde(rename = "fromLine")]
    pub from_line: u32,
    #[serde(rename = "lineCount")]
    pub line_count: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileReadResult {
    #[serde(rename = "file")]
    pub file: FileDocument,
    #[serde(rename = "source")]
    pub source: EditorContentSource,
    #[serde(rename = "fromLine")]
    pub from_line: u32,
    #[serde(rename = "toLine")]
    pub to_line: u32,
    #[serde(rename = "lines")]
    pub lines: Vec<EditorLine>,
    #[serde(rename = "saveFailure", skip_serializing_if = "Option::is_none")]
    pub save_failure: Option<EditorSaveFailure>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileWriteParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "edits")]
    pub edits: Vec<TextEdit>,
    #[serde(rename = "author")]
    pub author: FileAuthor,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileWriteResult {
    #[serde(rename = "file")]
    pub file: FileDocument,
    #[serde(rename = "changedLines")]
    pub changed_lines: Vec<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileSaveParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "keep", skip_serializing_if = "Option::is_none")]
    pub keep: Option<FileConflictChoice>,
    #[serde(rename = "baseRevision", skip_serializing_if = "Option::is_none")]
    pub base_revision: Option<Decimal>,
    #[serde(rename = "diskRevision", skip_serializing_if = "Option::is_none")]
    pub disk_revision: Option<Decimal>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileSaveResult {
    #[serde(rename = "file")]
    pub file: FileDocument,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileWatchParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "watch")]
    pub watch: bool,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileWatchResult {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "watching")]
    pub watching: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileVersion {
    #[serde(rename = "versionId")]
    pub version_id: Id,
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "author")]
    pub author: FileAuthor,
    #[serde(rename = "byteCount")]
    pub byte_count: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileHistoryParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "cursor", skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Id>,
    #[serde(rename = "limit")]
    pub limit: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileHistoryResult {
    #[serde(rename = "items")]
    pub items: Vec<FileVersion>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileRevertParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "versionId")]
    pub version_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileRevertResult {
    #[serde(rename = "file")]
    pub file: FileDocument,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileUndoParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileUndoResult {
    #[serde(rename = "file")]
    pub file: FileDocument,
    #[serde(rename = "applied")]
    pub applied: bool,
    #[serde(rename = "changedLines")]
    pub changed_lines: Vec<u32>,
    #[serde(rename = "cursor", skip_serializing_if = "Option::is_none")]
    pub cursor: Option<TextPosition>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ProjectEntryKind {
    #[serde(rename = "file")]
    File,
    #[serde(rename = "directory")]
    Directory,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectEntry {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "kind")]
    pub kind: ProjectEntryKind,
    #[serde(rename = "ignored")]
    pub ignored: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectTreeListParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "showIgnored", skip_serializing_if = "Option::is_none")]
    pub show_ignored: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectTreeListResult {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "entries")]
    pub entries: Vec<ProjectEntry>,
    #[serde(rename = "truncated")]
    pub truncated: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectTreeWatchParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "paths")]
    pub paths: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectTreeWatchResult {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "paths")]
    pub paths: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectTreeChangedEvent {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "paths")]
    pub paths: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectEntryCreateParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "kind")]
    pub kind: ProjectEntryKind,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectEntryCreateResult {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "entry")]
    pub entry: ProjectEntry,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectFolderCreateParams {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectFolderCreateResult {
    #[serde(rename = "path")]
    pub path: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FolderListParams {
    #[serde(rename = "path", skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(rename = "name", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FolderListResult {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "parent", skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(rename = "roots", skip_serializing_if = "Option::is_none")]
    pub roots: Option<Vec<String>>,
    #[serde(rename = "folders")]
    pub folders: Vec<String>,
    #[serde(rename = "truncated")]
    pub truncated: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectEntryRenameParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "from")]
    pub from: String,
    #[serde(rename = "to")]
    pub to: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectEntryRenameResult {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "from")]
    pub from: String,
    #[serde(rename = "to")]
    pub to: String,
    #[serde(rename = "files")]
    pub files: Vec<FileDocument>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectEntryRenamedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "from")]
    pub from: String,
    #[serde(rename = "to")]
    pub to: String,
    #[serde(rename = "files")]
    pub files: Vec<FileDocument>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ProjectDeleteOutcome {
    #[serde(rename = "trashed")]
    Trashed,
    #[serde(rename = "deleted")]
    Deleted,
    #[serde(rename = "needs_confirmation")]
    NeedsConfirmation,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectEntryDeleteParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "permanent", skip_serializing_if = "Option::is_none")]
    pub permanent: Option<bool>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectEntryDeleteResult {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "outcome")]
    pub outcome: ProjectDeleteOutcome,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditorTab {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "preview")]
    pub preview: bool,
    #[serde(rename = "previewRevision", skip_serializing_if = "Option::is_none")]
    pub preview_revision: Option<Decimal>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditorTabsListParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditorTabsListResult {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "tabs")]
    pub tabs: Vec<EditorTab>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditorTabsMoveParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "index")]
    pub index: u32,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditorTabsUpdatedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "tabs")]
    pub tabs: Vec<EditorTab>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileSearchMatch {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "range")]
    pub range: TextRange,
    #[serde(rename = "preview")]
    pub preview: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileSearchParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "scope", skip_serializing_if = "Option::is_none")]
    pub scope: Option<FileSearchScope>,
    #[serde(rename = "query")]
    pub query: String,
    #[serde(rename = "replacement", skip_serializing_if = "Option::is_none")]
    pub replacement: Option<String>,
    #[serde(rename = "caseSensitive")]
    pub case_sensitive: bool,
    #[serde(rename = "limit")]
    pub limit: u32,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileSearchResult {
    #[serde(rename = "items")]
    pub items: Vec<FileSearchMatch>,
    #[serde(rename = "replaced")]
    pub replaced: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum FileFindDirection {
    #[serde(rename = "next")]
    Next,
    #[serde(rename = "previous")]
    Previous,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileFindQuery {
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "caseSensitive")]
    pub case_sensitive: bool,
    #[serde(rename = "wholeWord")]
    pub whole_word: bool,
    #[serde(rename = "regex")]
    pub regex: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileFindParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "query")]
    pub query: FileFindQuery,
    #[serde(rename = "from")]
    pub from: TextPosition,
    #[serde(rename = "direction")]
    pub direction: FileFindDirection,
    #[serde(rename = "visibleFromLine", skip_serializing_if = "Option::is_none")]
    pub visible_from_line: Option<u32>,
    #[serde(rename = "visibleLineCount", skip_serializing_if = "Option::is_none")]
    pub visible_line_count: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileFindMatch {
    #[serde(rename = "index")]
    pub index: u32,
    #[serde(rename = "range")]
    pub range: TextRange,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileFindResult {
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "total")]
    pub total: u32,
    #[serde(rename = "current", skip_serializing_if = "Option::is_none")]
    pub current: Option<FileFindMatch>,
    #[serde(rename = "visible")]
    pub visible: Vec<TextRange>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileReplaceParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "query")]
    pub query: FileFindQuery,
    #[serde(rename = "replacement")]
    pub replacement: String,
    #[serde(rename = "range", skip_serializing_if = "Option::is_none")]
    pub range: Option<TextRange>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileReplaceResult {
    #[serde(rename = "file")]
    pub file: FileDocument,
    #[serde(rename = "replaced")]
    pub replaced: u32,
    #[serde(rename = "changedLines")]
    pub changed_lines: Vec<u32>,
    #[serde(rename = "cursor", skip_serializing_if = "Option::is_none")]
    pub cursor: Option<TextPosition>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileSymbol {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "kind")]
    pub kind: FileSymbolKind,
    #[serde(rename = "range")]
    pub range: TextRange,
    #[serde(rename = "selectionRange")]
    pub selection_range: TextRange,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileSymbolsParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileSymbolsResult {
    #[serde(rename = "items")]
    pub items: Vec<FileSymbol>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileLocation {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "range")]
    pub range: TextRange,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FilePositionParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "position")]
    pub position: TextPosition,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileDefinitionResult {
    #[serde(rename = "location", skip_serializing_if = "Option::is_none")]
    pub location: Option<FileLocation>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileReferencesResult {
    #[serde(rename = "items")]
    pub items: Vec<FileLocation>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileDiagnostic {
    #[serde(rename = "diagnosticId")]
    pub diagnostic_id: Id,
    #[serde(rename = "range")]
    pub range: TextRange,
    #[serde(rename = "severity")]
    pub severity: DiagnosticSeverity,
    #[serde(rename = "message")]
    pub message: String,
    #[serde(rename = "source")]
    pub source: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileDiagnosticsParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileDiagnosticsResult {
    #[serde(rename = "items")]
    pub items: Vec<FileDiagnostic>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileBlame {
    #[serde(rename = "line")]
    pub line: u32,
    #[serde(rename = "commit")]
    pub commit: String,
    #[serde(rename = "author")]
    pub author: String,
    #[serde(rename = "summary")]
    pub summary: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DiffLine {
    #[serde(rename = "kind")]
    pub kind: DiffLineKind,
    #[serde(rename = "oldLine", skip_serializing_if = "Option::is_none")]
    pub old_line: Option<u32>,
    #[serde(rename = "newLine", skip_serializing_if = "Option::is_none")]
    pub new_line: Option<u32>,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "author", skip_serializing_if = "Option::is_none")]
    pub author: Option<FileAuthor>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DiffHunk {
    #[serde(rename = "hunkId")]
    pub hunk_id: Id,
    #[serde(rename = "oldStart")]
    pub old_start: u32,
    #[serde(rename = "oldLines")]
    pub old_lines: u32,
    #[serde(rename = "newStart")]
    pub new_start: u32,
    #[serde(rename = "newLines")]
    pub new_lines: u32,
    #[serde(rename = "lines")]
    pub lines: Vec<DiffLine>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileDiffParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileDiffResult {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "hunks")]
    pub hunks: Vec<DiffHunk>,
    #[serde(rename = "blame")]
    pub blame: Vec<FileBlame>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileFormatParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileFormatResult {
    #[serde(rename = "file")]
    pub file: FileDocument,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditorReviewParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "hunkId")]
    pub hunk_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditorReviewResult {
    #[serde(rename = "file")]
    pub file: FileDocument,
    #[serde(rename = "hunkId")]
    pub hunk_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditorReviewCommentParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "range")]
    pub range: TextRange,
    #[serde(rename = "body")]
    pub body: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditorReviewCommentResult {
    #[serde(rename = "commentId")]
    pub comment_id: Id,
    #[serde(rename = "taskId", skip_serializing_if = "Option::is_none")]
    pub task_id: Option<Id>,
    #[serde(rename = "delivered")]
    pub delivered: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LspServerStatus {
    #[serde(rename = "language")]
    pub language: EditorLanguage,
    #[serde(rename = "state")]
    pub state: LspState,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "detail", skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(rename = "safeMode", skip_serializing_if = "Option::is_none")]
    pub safe_mode: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LspStatusParams {
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "language", skip_serializing_if = "Option::is_none")]
    pub language: Option<EditorLanguage>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LspStatusResult {
    #[serde(rename = "servers")]
    pub servers: Vec<LspServerStatus>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileChangedOnDiskEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "diskRevision")]
    pub disk_revision: Decimal,
    #[serde(rename = "changedLines")]
    pub changed_lines: Vec<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileSavedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "file")]
    pub file: FileDocument,
    #[serde(rename = "by")]
    pub by: FileAuthor,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileSaveFailedEvent {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "reason")]
    pub reason: EditorSaveFailure,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum FileConflictChoice {
    #[serde(rename = "draft")]
    Draft,
    #[serde(rename = "disk")]
    Disk,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileConflictEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "draftRevision")]
    pub draft_revision: Decimal,
    #[serde(rename = "diskRevision")]
    pub disk_revision: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LspDiagnosticsEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "items")]
    pub items: Vec<FileDiagnostic>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditorAgentCursorEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "position")]
    pub position: TextPosition,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditorReviewRequestedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "hunks")]
    pub hunks: Vec<DiffHunk>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ClientCapability {
    #[serde(rename = "web_host")]
    WebHost,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum EngineCapability {
    #[serde(rename = "terminal")]
    Terminal,
    #[serde(rename = "workspaces")]
    Workspaces,
    #[serde(rename = "snapshot-parts")]
    SnapshotParts,
    #[serde(rename = "event-replay")]
    EventReplay,
    #[serde(rename = "terminal-replay")]
    TerminalReplay,
    #[serde(rename = "device-pairing")]
    DevicePairing,
    #[serde(rename = "workspace-tasks")]
    WorkspaceTasks,
    #[serde(rename = "subscription-usage")]
    SubscriptionUsage,
    #[serde(rename = "push")]
    Push,
    #[serde(rename = "ink-recognition")]
    InkRecognition,
    #[serde(rename = "pairing-code")]
    PairingCode,
    #[serde(rename = "avatars")]
    Avatars,
    #[serde(rename = "session-move")]
    SessionMove,
    #[serde(rename = "view-say")]
    ViewSay,
    #[serde(rename = "conflict-choice")]
    ConflictChoice,
    #[serde(rename = "folder-list")]
    FolderList,
    #[serde(rename = "terminal-messages")]
    TerminalMessages,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WebInteractionMode {
    #[serde(rename = "structured")]
    Structured,
    #[serde(rename = "human")]
    Human,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WebNavigationAction {
    #[serde(rename = "back")]
    Back,
    #[serde(rename = "forward")]
    Forward,
    #[serde(rename = "reload")]
    Reload,
    #[serde(rename = "reload_ignoring_cache")]
    ReloadIgnoringCache,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WebViewportPreset {
    #[serde(rename = "iphone_se")]
    IphoneSe,
    #[serde(rename = "iphone_15_pro")]
    Iphone15Pro,
    #[serde(rename = "ipad")]
    Ipad,
    #[serde(rename = "responsive")]
    Responsive,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WebConsoleLevel {
    #[serde(rename = "debug")]
    Debug,
    #[serde(rename = "info")]
    Info,
    #[serde(rename = "warning")]
    Warning,
    #[serde(rename = "error")]
    Error,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WebSessionState {
    #[serde(rename = "anonymous")]
    Anonymous,
    #[serde(rename = "permission_required")]
    PermissionRequired,
    #[serde(rename = "granted")]
    Granted,
    #[serde(rename = "incognito")]
    Incognito,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WebCommandKind {
    #[serde(rename = "navigate")]
    Navigate,
    #[serde(rename = "snapshot")]
    Snapshot,
    #[serde(rename = "click")]
    Click,
    #[serde(rename = "type")]
    Type,
    #[serde(rename = "press")]
    Press,
    #[serde(rename = "hover")]
    Hover,
    #[serde(rename = "select")]
    Select,
    #[serde(rename = "scroll")]
    Scroll,
    #[serde(rename = "wait")]
    Wait,
    #[serde(rename = "evaluate")]
    Evaluate,
    #[serde(rename = "screenshot")]
    Screenshot,
    #[serde(rename = "read")]
    Read,
    #[serde(rename = "console")]
    Console,
    #[serde(rename = "network")]
    Network,
    #[serde(rename = "resize")]
    Resize,
    #[serde(rename = "close")]
    Close,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebViewport {
    #[serde(rename = "width")]
    pub width: u32,
    #[serde(rename = "height")]
    pub height: u32,
    #[serde(rename = "preset")]
    pub preset: WebViewportPreset,
    #[serde(rename = "zoomPercent")]
    pub zoom_percent: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebRect {
    #[serde(rename = "x")]
    pub x: i64,
    #[serde(rename = "y")]
    pub y: i64,
    #[serde(rename = "width")]
    pub width: u32,
    #[serde(rename = "height")]
    pub height: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebSnapshotNode {
    #[serde(rename = "ref")]
    pub r#ref: Id,
    #[serde(rename = "role")]
    pub role: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "state")]
    pub state: String,
    #[serde(rename = "value", skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(rename = "rect")]
    pub rect: WebRect,
    #[serde(rename = "parentRef", skip_serializing_if = "Option::is_none")]
    pub parent_ref: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebConsoleEntry {
    #[serde(rename = "sequence")]
    pub sequence: Decimal,
    #[serde(rename = "level")]
    pub level: WebConsoleLevel,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "source")]
    pub source: String,
    #[serde(rename = "at")]
    pub at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebNetworkEntry {
    #[serde(rename = "sequence")]
    pub sequence: Decimal,
    #[serde(rename = "method")]
    pub method: String,
    #[serde(rename = "url")]
    pub url: String,
    #[serde(rename = "status")]
    pub status: u32,
    #[serde(rename = "durationMs")]
    pub duration_ms: u32,
    #[serde(rename = "bytes")]
    pub bytes: Decimal,
    #[serde(rename = "at")]
    pub at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LocalServer {
    #[serde(rename = "port")]
    pub port: u32,
    #[serde(rename = "pid")]
    pub pid: u32,
    #[serde(rename = "command")]
    pub command: String,
    #[serde(rename = "cwd")]
    pub cwd: String,
    #[serde(rename = "title", skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebComputedStyles {
    #[serde(rename = "boxSizing")]
    pub box_sizing: String,
    #[serde(rename = "color")]
    pub color: String,
    #[serde(rename = "background")]
    pub background: String,
    #[serde(rename = "font")]
    pub font: String,
    #[serde(rename = "border")]
    pub border: String,
    #[serde(rename = "borderRadius")]
    pub border_radius: String,
    #[serde(rename = "display")]
    pub display: String,
    #[serde(rename = "position")]
    pub position: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebAccessibility {
    #[serde(rename = "role")]
    pub role: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "state")]
    pub state: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebComponentSource {
    #[serde(rename = "framework")]
    pub framework: String,
    #[serde(rename = "component")]
    pub component: String,
    #[serde(rename = "sourceFile", skip_serializing_if = "Option::is_none")]
    pub source_file: Option<String>,
    #[serde(rename = "line", skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebPickedElement {
    #[serde(rename = "selector")]
    pub selector: String,
    #[serde(rename = "path")]
    pub path: Vec<String>,
    #[serde(rename = "outerHtml")]
    pub outer_html: String,
    #[serde(rename = "styles")]
    pub styles: WebComputedStyles,
    #[serde(rename = "accessibility")]
    pub accessibility: WebAccessibility,
    #[serde(rename = "viewportRect")]
    pub viewport_rect: WebRect,
    #[serde(rename = "pageRect")]
    pub page_rect: WebRect,
    #[serde(rename = "image")]
    pub image: AttachmentRef,
    #[serde(rename = "component", skip_serializing_if = "Option::is_none")]
    pub component: Option<WebComponentSource>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebElementPackage {
    #[serde(rename = "url")]
    pub url: String,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "elements")]
    pub elements: Vec<WebPickedElement>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebOpenParams {
    #[serde(rename = "url", skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(rename = "path", skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "newPane", skip_serializing_if = "Option::is_none")]
    pub new_pane: Option<bool>,
    #[serde(rename = "incognito", skip_serializing_if = "Option::is_none")]
    pub incognito: Option<bool>,
    #[serde(rename = "mode", skip_serializing_if = "Option::is_none")]
    pub mode: Option<WebInteractionMode>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebOpenResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebNavigateParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "url", skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(rename = "action", skip_serializing_if = "Option::is_none")]
    pub action: Option<WebNavigationAction>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebNavigateResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "accepted")]
    pub accepted: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebSnapshotParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "screenshot", skip_serializing_if = "Option::is_none")]
    pub screenshot: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebSnapshotResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "navigationGeneration")]
    pub navigation_generation: Decimal,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "url")]
    pub url: String,
    #[serde(rename = "nodes")]
    pub nodes: Vec<WebSnapshotNode>,
    #[serde(rename = "truncated")]
    pub truncated: bool,
    #[serde(rename = "screenshot", skip_serializing_if = "Option::is_none")]
    pub screenshot: Option<AttachmentRef>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebActionResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "completed")]
    pub completed: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebClickParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "ref")]
    pub r#ref: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebTypeParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "ref")]
    pub r#ref: Id,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "submit", skip_serializing_if = "Option::is_none")]
    pub submit: Option<bool>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebPressParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebHoverParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "ref")]
    pub r#ref: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebSelectParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "ref")]
    pub r#ref: Id,
    #[serde(rename = "value")]
    pub value: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebScrollParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub r#ref: Option<Id>,
    #[serde(rename = "dx")]
    pub dx: i64,
    #[serde(rename = "dy")]
    pub dy: i64,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebWaitParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "text", skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(rename = "selector", skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    #[serde(rename = "networkIdle", skip_serializing_if = "Option::is_none")]
    pub network_idle: Option<bool>,
    #[serde(rename = "timeoutMs")]
    pub timeout_ms: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebWaitResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "matched")]
    pub matched: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebEvaluateParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "js")]
    pub js: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebEvaluateResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "value")]
    pub value: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebScreenshotParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "fullPage", skip_serializing_if = "Option::is_none")]
    pub full_page: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebScreenshotResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "image")]
    pub image: AttachmentRef,
    #[serde(rename = "endOfPage", skip_serializing_if = "Option::is_none")]
    pub end_of_page: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebReadParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "screens", skip_serializing_if = "Option::is_none")]
    pub screens: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebReadLink {
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "href")]
    pub href: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebReadResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "navigationGeneration")]
    pub navigation_generation: Decimal,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "url")]
    pub url: String,
    #[serde(rename = "screens")]
    pub screens: u32,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "links")]
    pub links: Vec<WebReadLink>,
    #[serde(rename = "endOfPage")]
    pub end_of_page: bool,
    #[serde(rename = "truncated")]
    pub truncated: bool,
    #[serde(rename = "image")]
    pub image: AttachmentRef,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebConsoleParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "since", skip_serializing_if = "Option::is_none")]
    pub since: Option<Decimal>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebConsoleResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "entries")]
    pub entries: Vec<WebConsoleEntry>,
    #[serde(rename = "next")]
    pub next: Decimal,
    #[serde(rename = "truncated")]
    pub truncated: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebNetworkParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "since", skip_serializing_if = "Option::is_none")]
    pub since: Option<Decimal>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebNetworkResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "entries")]
    pub entries: Vec<WebNetworkEntry>,
    #[serde(rename = "next")]
    pub next: Decimal,
    #[serde(rename = "truncated")]
    pub truncated: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebResizeParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "preset", skip_serializing_if = "Option::is_none")]
    pub preset: Option<WebViewportPreset>,
    #[serde(rename = "width", skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(rename = "height", skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(rename = "rotate", skip_serializing_if = "Option::is_none")]
    pub rotate: Option<bool>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebResizeResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "viewport")]
    pub viewport: WebViewport,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebCloseParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebCloseResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebCommandParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "command")]
    pub command: WebCommandKind,
    #[serde(rename = "args")]
    pub args: JsonValue,
    #[serde(rename = "timeoutMs")]
    pub timeout_ms: u32,
    #[serde(rename = "operationKey")]
    pub operation_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebCommandResult {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "value", skip_serializing_if = "Option::is_none")]
    pub value: Option<JsonValue>,
    #[serde(rename = "cookiesPresent", skip_serializing_if = "Option::is_none")]
    pub cookies_present: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ServersLocalListParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ServersLocalListResult {
    #[serde(rename = "servers")]
    pub servers: Vec<LocalServer>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebHostNavigatedParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "navigationGeneration")]
    pub navigation_generation: Decimal,
    #[serde(rename = "url")]
    pub url: String,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebHostNavigatedResult {
    #[serde(rename = "accepted")]
    pub accepted: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebHostConsoleCountsParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "warnings")]
    pub warnings: u32,
    #[serde(rename = "errors")]
    pub errors: u32,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebHostConsoleCountsResult {
    #[serde(rename = "accepted")]
    pub accepted: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebNavigatedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "navigationGeneration")]
    pub navigation_generation: Decimal,
    #[serde(rename = "url")]
    pub url: String,
    #[serde(rename = "title")]
    pub title: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebConsoleCountsEvent {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "warnings")]
    pub warnings: u32,
    #[serde(rename = "errors")]
    pub errors: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebAgentDrivingEvent {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "on")]
    pub on: bool,
    #[serde(rename = "domain", skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ServersLocalChangedEvent {
    #[serde(rename = "servers")]
    pub servers: Vec<LocalServer>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PermissionRequestKind {
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "web_session")]
    WebSession,
    #[serde(rename = "web_evaluate")]
    WebEvaluate,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WritingKind {
    #[serde(rename = "text")]
    Text,
    #[serde(rename = "presentation")]
    Presentation,
    #[serde(rename = "screenplay")]
    Screenplay,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WritingSection {
    #[serde(rename = "texts")]
    Texts,
    #[serde(rename = "presentations")]
    Presentations,
    #[serde(rename = "screenplays")]
    Screenplays,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WritingFont {
    #[serde(rename = "reading_serif")]
    ReadingSerif,
    #[serde(rename = "classic_serif")]
    ClassicSerif,
    #[serde(rename = "sans")]
    Sans,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WritingFormatKind {
    #[serde(rename = "heading_1")]
    Heading1,
    #[serde(rename = "heading_2")]
    Heading2,
    #[serde(rename = "heading_3")]
    Heading3,
    #[serde(rename = "bold")]
    Bold,
    #[serde(rename = "italic")]
    Italic,
    #[serde(rename = "bullet_list")]
    BulletList,
    #[serde(rename = "numbered_list")]
    NumberedList,
    #[serde(rename = "quote")]
    Quote,
    #[serde(rename = "link")]
    Link,
    #[serde(rename = "image")]
    Image,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ScreenplayElementKind {
    #[serde(rename = "scene_heading")]
    SceneHeading,
    #[serde(rename = "action")]
    Action,
    #[serde(rename = "character")]
    Character,
    #[serde(rename = "parenthetical")]
    Parenthetical,
    #[serde(rename = "dialogue")]
    Dialogue,
    #[serde(rename = "transition")]
    Transition,
    #[serde(rename = "shot")]
    Shot,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum BeatCategory {
    #[serde(rename = "story")]
    Story,
    #[serde(rename = "character")]
    Character,
    #[serde(rename = "setting")]
    Setting,
    #[serde(rename = "research")]
    Research,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingDocument {
    #[serde(rename = "file")]
    pub file: FileDocument,
    #[serde(rename = "kind")]
    pub kind: WritingKind,
    #[serde(rename = "section")]
    pub section: WritingSection,
    #[serde(rename = "sidecarRevision")]
    pub sidecar_revision: Decimal,
    #[serde(rename = "font")]
    pub font: WritingFont,
    #[serde(rename = "focusMode")]
    pub focus_mode: bool,
    #[serde(rename = "fullWidth")]
    pub full_width: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingSectionEntry {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "kind")]
    pub kind: WritingKind,
    #[serde(rename = "section")]
    pub section: WritingSection,
    #[serde(rename = "fileId", skip_serializing_if = "Option::is_none")]
    pub file_id: Option<Id>,
    #[serde(rename = "modifiedAt")]
    pub modified_at: String,
    #[serde(rename = "byteCount")]
    pub byte_count: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingSlide {
    #[serde(rename = "index")]
    pub index: u32,
    #[serde(rename = "startLine")]
    pub start_line: u32,
    #[serde(rename = "endLine")]
    pub end_line: u32,
    #[serde(rename = "heading")]
    pub heading: String,
    #[serde(rename = "notes")]
    pub notes: String,
    #[serde(rename = "imagePaths")]
    pub image_paths: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ScreenplayElement {
    #[serde(rename = "elementId")]
    pub element_id: Id,
    #[serde(rename = "kind")]
    pub kind: ScreenplayElementKind,
    #[serde(rename = "startLine")]
    pub start_line: u32,
    #[serde(rename = "endLine")]
    pub end_line: u32,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "sceneId", skip_serializing_if = "Option::is_none")]
    pub scene_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ScreenplayScene {
    #[serde(rename = "sceneId")]
    pub scene_id: Id,
    #[serde(rename = "ordinal")]
    pub ordinal: u32,
    #[serde(rename = "heading")]
    pub heading: String,
    #[serde(rename = "line")]
    pub line: u32,
    #[serde(rename = "referenceImage", skip_serializing_if = "Option::is_none")]
    pub reference_image: Option<String>,
    #[serde(rename = "caption", skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(rename = "promptIdea", skip_serializing_if = "Option::is_none")]
    pub prompt_idea: Option<String>,
    #[serde(rename = "linkedBeatIds")]
    pub linked_beat_ids: Vec<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingVariant {
    #[serde(rename = "variantId")]
    pub variant_id: Id,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "author")]
    pub author: FileAuthor,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingLineVariants {
    #[serde(rename = "lineId")]
    pub line_id: Id,
    #[serde(rename = "line")]
    pub line: u32,
    #[serde(rename = "alternates")]
    pub alternates: Vec<WritingVariant>,
    #[serde(rename = "selectedIndex")]
    pub selected_index: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BeatCard {
    #[serde(rename = "beatId")]
    pub beat_id: Id,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "body")]
    pub body: String,
    #[serde(rename = "category")]
    pub category: BeatCategory,
    #[serde(rename = "order")]
    pub order: u32,
    #[serde(rename = "sceneId", skip_serializing_if = "Option::is_none")]
    pub scene_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingSectionListParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "section")]
    pub section: WritingSection,
    #[serde(rename = "cursor", skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Id>,
    #[serde(rename = "limit")]
    pub limit: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingSectionListResult {
    #[serde(rename = "entries")]
    pub entries: Vec<WritingSectionEntry>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingDocumentCreateParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "section")]
    pub section: WritingSection,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "relativeFolder", skip_serializing_if = "Option::is_none")]
    pub relative_folder: Option<String>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingDocumentCreateResult {
    #[serde(rename = "document")]
    pub document: WritingDocument,
    #[serde(rename = "pane")]
    pub pane: Pane,
    #[serde(rename = "viewport")]
    pub viewport: FileReadResult,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingDocumentOpenParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "kind")]
    pub kind: WritingKind,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingDocumentOpenResult {
    #[serde(rename = "document")]
    pub document: WritingDocument,
    #[serde(rename = "pane")]
    pub pane: Pane,
    #[serde(rename = "viewport")]
    pub viewport: FileReadResult,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingStructureParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingStructureResult {
    #[serde(rename = "document")]
    pub document: WritingDocument,
    #[serde(rename = "slides")]
    pub slides: Vec<WritingSlide>,
    #[serde(rename = "scenes")]
    pub scenes: Vec<ScreenplayScene>,
    #[serde(rename = "elements")]
    pub elements: Vec<ScreenplayElement>,
    #[serde(rename = "variants")]
    pub variants: Vec<WritingLineVariants>,
    #[serde(rename = "beats")]
    pub beats: Vec<BeatCard>,
    #[serde(rename = "wordCount")]
    pub word_count: u32,
    #[serde(rename = "truncated")]
    pub truncated: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingFormatParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "range")]
    pub range: TextRange,
    #[serde(rename = "kind")]
    pub kind: WritingFormatKind,
    #[serde(rename = "value", skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(rename = "image", skip_serializing_if = "Option::is_none")]
    pub image: Option<AttachmentRef>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingFormatResult {
    #[serde(rename = "file")]
    pub file: FileDocument,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingAssetReadParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "asset")]
    pub asset: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingAssetReadResult {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "image")]
    pub image: AttachmentRef,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingPreferencesParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "font", skip_serializing_if = "Option::is_none")]
    pub font: Option<WritingFont>,
    #[serde(rename = "focusMode", skip_serializing_if = "Option::is_none")]
    pub focus_mode: Option<bool>,
    #[serde(rename = "fullWidth", skip_serializing_if = "Option::is_none")]
    pub full_width: Option<bool>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingPreferencesResult {
    #[serde(rename = "document")]
    pub document: WritingDocument,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingVariantRequestParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "lineId")]
    pub line_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "agentPaneId")]
    pub agent_pane_id: Id,
    #[serde(rename = "instruction", skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingVariantRequestResult {
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "delivered")]
    pub delivered: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingVariantAddParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "lineId")]
    pub line_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingVariantSelectParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "lineId")]
    pub line_id: Id,
    #[serde(rename = "variantId")]
    pub variant_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingVariantRemoveParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "lineId")]
    pub line_id: Id,
    #[serde(rename = "variantId")]
    pub variant_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingVariantResult {
    #[serde(rename = "document")]
    pub document: WritingDocument,
    #[serde(rename = "variants")]
    pub variants: WritingLineVariants,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingBeatListParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingBeatListResult {
    #[serde(rename = "beats")]
    pub beats: Vec<BeatCard>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingBeatPutParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "beatId", skip_serializing_if = "Option::is_none")]
    pub beat_id: Option<Id>,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "body")]
    pub body: String,
    #[serde(rename = "category")]
    pub category: BeatCategory,
    #[serde(rename = "order")]
    pub order: u32,
    #[serde(rename = "sceneId", skip_serializing_if = "Option::is_none")]
    pub scene_id: Option<Id>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingBeatDeleteParams {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "beatId")]
    pub beat_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingBeatResult {
    #[serde(rename = "document")]
    pub document: WritingDocument,
    #[serde(rename = "beat", skip_serializing_if = "Option::is_none")]
    pub beat: Option<BeatCard>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WritingChangedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "sidecarRevision")]
    pub sidecar_revision: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum HarnessSource {
    #[serde(rename = "built_in")]
    BuiltIn,
    #[serde(rename = "custom")]
    Custom,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum HarnessSetupState {
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "not_checked")]
    NotChecked,
    #[serde(rename = "not_installed")]
    NotInstalled,
    #[serde(rename = "sign_in")]
    SignIn,
    #[serde(rename = "check_setup")]
    CheckSetup,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum HarnessSetupReason {
    #[serde(rename = "never_started")]
    NeverStarted,
    #[serde(rename = "executable_missing")]
    ExecutableMissing,
    #[serde(rename = "registry_package_unverified")]
    RegistryPackageUnverified,
    #[serde(rename = "authentication_required")]
    AuthenticationRequired,
    #[serde(rename = "session_failed")]
    SessionFailed,
    #[serde(rename = "launch_failed")]
    LaunchFailed,
    #[serde(rename = "environment_unavailable")]
    EnvironmentUnavailable,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum HarnessEnvironmentIssue {
    #[serde(rename = "missing_shell")]
    MissingShell,
    #[serde(rename = "unsupported_shell")]
    UnsupportedShell,
    #[serde(rename = "unavailable_shell")]
    UnavailableShell,
    #[serde(rename = "probe_failed")]
    ProbeFailed,
    #[serde(rename = "probe_timed_out")]
    ProbeTimedOut,
    #[serde(rename = "output_too_large")]
    OutputTooLarge,
    #[serde(rename = "invalid_output")]
    InvalidOutput,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HarnessEnvironmentVariable {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "value")]
    pub value: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ExperimentHookEvent {
    #[serde(rename = "UserPromptSubmit")]
    UserPromptSubmit,
    #[serde(rename = "PermissionRequest")]
    PermissionRequest,
    #[serde(rename = "PostToolUse")]
    PostToolUse,
    #[serde(rename = "PostToolUseFailure")]
    PostToolUseFailure,
    #[serde(rename = "Stop")]
    Stop,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneExperimentHookParams {
    #[serde(rename = "event")]
    pub event: ExperimentHookEvent,
    #[serde(rename = "capability")]
    pub capability: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneExperimentHookResult {
    #[serde(rename = "recorded")]
    pub recorded: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InkPoint {
    #[serde(rename = "x")]
    pub x: f64,
    #[serde(rename = "y")]
    pub y: f64,
    #[serde(rename = "t")]
    pub t: u32,
}
pub type InkStroke = Vec<InkPoint>;
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InkRecognizeParams {
    #[serde(rename = "strokes")]
    pub strokes: Vec<InkStroke>,
    #[serde(rename = "languages")]
    pub languages: Vec<String>,
    #[serde(rename = "maxCandidates", skip_serializing_if = "Option::is_none")]
    pub max_candidates: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InkCandidate {
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "score", skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InkRecognizeResult {
    #[serde(rename = "candidates")]
    pub candidates: Vec<InkCandidate>,
    #[serde(rename = "recognizer")]
    pub recognizer: String,
    #[serde(rename = "language")]
    pub language: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum InkUnsupportedReason {
    #[serde(rename = "no_os_support")]
    NoOsSupport,
    #[serde(rename = "language_pack_missing")]
    LanguagePackMissing,
    #[serde(rename = "model_not_installed")]
    ModelNotInstalled,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarVoice {
    #[serde(rename = "providerId")]
    pub provider_id: String,
    #[serde(rename = "voiceId")]
    pub voice_id: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarHearing {
    #[serde(rename = "providerId")]
    pub provider_id: String,
    #[serde(rename = "language", skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Avatar {
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "kind")]
    pub kind: String,
    #[serde(rename = "sourceHash")]
    pub source_hash: String,
    #[serde(rename = "imageProvider", skip_serializing_if = "Option::is_none")]
    pub image_provider: Option<String>,
    #[serde(rename = "imageModel", skip_serializing_if = "Option::is_none")]
    pub image_model: Option<String>,
    #[serde(rename = "voice", skip_serializing_if = "Option::is_none")]
    pub voice: Option<AvatarVoice>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "build", skip_serializing_if = "Option::is_none")]
    pub build: Option<AvatarBuild>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarBuild {
    #[serde(rename = "state")]
    pub state: String,
    #[serde(rename = "failure", skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    #[serde(rename = "packageHash", skip_serializing_if = "Option::is_none")]
    pub package_hash: Option<String>,
    #[serde(rename = "files", skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<AvatarPackageFile>>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarPackageFile {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "bytes")]
    pub bytes: Decimal,
    #[serde(rename = "sha256")]
    pub sha256: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarBinding {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(rename = "effort", skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(rename = "hearing", skip_serializing_if = "Option::is_none")]
    pub hearing: Option<AvatarHearing>,
    #[serde(rename = "voice", skip_serializing_if = "Option::is_none")]
    pub voice: Option<AvatarVoice>,
    #[serde(rename = "persona")]
    pub persona: String,
    #[serde(rename = "revision")]
    pub revision: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarListParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarListResult {
    #[serde(rename = "avatars")]
    pub avatars: Vec<Avatar>,
    #[serde(rename = "bindings")]
    pub bindings: Vec<AvatarBinding>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarCreateParams {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "kind")]
    pub kind: String,
    #[serde(rename = "picture")]
    pub picture: AttachmentRef,
    #[serde(rename = "imageProvider", skip_serializing_if = "Option::is_none")]
    pub image_provider: Option<String>,
    #[serde(rename = "imageModel", skip_serializing_if = "Option::is_none")]
    pub image_model: Option<String>,
    #[serde(rename = "voice", skip_serializing_if = "Option::is_none")]
    pub voice: Option<AvatarVoice>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarCreateResult {
    #[serde(rename = "avatar")]
    pub avatar: Avatar,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarRenameParams {
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarRenameResult {
    #[serde(rename = "avatar")]
    pub avatar: Avatar,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarDeleteParams {
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarDeleteResult {
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "removed")]
    pub removed: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarAssignParams {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(rename = "effort", skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(rename = "hearing", skip_serializing_if = "Option::is_none")]
    pub hearing: Option<AvatarHearing>,
    #[serde(rename = "voice", skip_serializing_if = "Option::is_none")]
    pub voice: Option<AvatarVoice>,
    #[serde(rename = "persona", skip_serializing_if = "Option::is_none")]
    pub persona: Option<String>,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(
        rename = "acknowledgedPackage",
        skip_serializing_if = "Option::is_none"
    )]
    pub acknowledged_package: Option<String>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarAssignResult {
    #[serde(rename = "binding")]
    pub binding: AvatarBinding,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarChangedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "avatar", skip_serializing_if = "Option::is_none")]
    pub avatar: Option<Avatar>,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "binding", skip_serializing_if = "Option::is_none")]
    pub binding: Option<AvatarBinding>,
    #[serde(rename = "removed", skip_serializing_if = "Option::is_none")]
    pub removed: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarImageProvider {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "summary")]
    pub summary: String,
    #[serde(rename = "locality")]
    pub locality: String,
    #[serde(rename = "sends")]
    pub sends: Vec<String>,
    #[serde(rename = "license")]
    pub license: AvatarImageLicense,
    #[serde(rename = "needsKey")]
    pub needs_key: bool,
    #[serde(rename = "keySet")]
    pub key_set: bool,
    #[serde(rename = "keyHosts")]
    pub key_hosts: Vec<String>,
    #[serde(rename = "endpoint", skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(rename = "takesModel")]
    pub takes_model: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarImageLicense {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "commercialUse", skip_serializing_if = "Option::is_none")]
    pub commercial_use: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarProvidersParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarProvidersResult {
    #[serde(rename = "providers")]
    pub providers: Vec<AvatarImageProvider>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarProviderKeySetParams {
    #[serde(rename = "providerId")]
    pub provider_id: String,
    #[serde(rename = "endpoint", skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(rename = "key")]
    pub key: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarProviderKeyClearParams {
    #[serde(rename = "providerId")]
    pub provider_id: String,
    #[serde(rename = "endpoint", skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarProviderKeyResult {
    #[serde(rename = "provider")]
    pub provider: AvatarImageProvider,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarBuildParams {
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "framesFolder")]
    pub frames_folder: String,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarBuildResult {
    #[serde(rename = "avatar")]
    pub avatar: Avatar,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarPackageReadParams {
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "packageHash")]
    pub package_hash: String,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "offset")]
    pub offset: Decimal,
    #[serde(rename = "length")]
    pub length: Decimal,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarPackageReadResult {
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "packageHash")]
    pub package_hash: String,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "offset")]
    pub offset: Decimal,
    #[serde(rename = "size")]
    pub size: Decimal,
    #[serde(rename = "data")]
    pub data: AttachmentRef,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarBuildProgressEvent {
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "stage")]
    pub stage: String,
    #[serde(rename = "done")]
    pub done: u32,
    #[serde(rename = "total")]
    pub total: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarModel {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "bytes", skip_serializing_if = "Option::is_none")]
    pub bytes: Option<Decimal>,
    #[serde(rename = "installed")]
    pub installed: bool,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarModelsStatus {
    #[serde(rename = "models")]
    pub models: Vec<AvatarModel>,
    #[serde(rename = "installing")]
    pub installing: bool,
    #[serde(rename = "failure", skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarModelsStatusParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarModelsInstallParams {}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarFramesGenerateParams {
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "providerId")]
    pub provider_id: String,
    #[serde(rename = "endpoint", skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AvatarModelsProgressEvent {
    #[serde(rename = "stage")]
    pub stage: String,
    #[serde(rename = "done")]
    pub done: u32,
    #[serde(rename = "total")]
    pub total: u32,
}
pub type MoveHash = String;
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MoveState {
    #[serde(rename = "preparing")]
    Preparing,
    #[serde(rename = "prepared")]
    Prepared,
    #[serde(rename = "committing")]
    Committing,
    #[serde(rename = "committed")]
    Committed,
    #[serde(rename = "released")]
    Released,
    #[serde(rename = "receiving")]
    Receiving,
    #[serde(rename = "received")]
    Received,
    #[serde(rename = "materializing")]
    Materializing,
    #[serde(rename = "arrived")]
    Arrived,
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "started")]
    Started,
    #[serde(rename = "cancelled")]
    Cancelled,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MoveSide {
    #[serde(rename = "source")]
    Source,
    #[serde(rename = "target")]
    Target,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MoveRefusal {
    #[serde(rename = "engine_too_old")]
    EngineTooOld,
    #[serde(rename = "repository_not_found")]
    RepositoryNotFound,
    #[serde(rename = "no_origin")]
    NoOrigin,
    #[serde(rename = "base_missing")]
    BaseMissing,
    #[serde(rename = "harness_not_installed")]
    HarnessNotInstalled,
    #[serde(rename = "harness_needs_login")]
    HarnessNeedsLogin,
    #[serde(rename = "folder_not_trusted")]
    FolderNotTrusted,
    #[serde(rename = "no_space")]
    NoSpace,
    #[serde(rename = "unsafe_path")]
    UnsafePath,
    #[serde(rename = "too_many_moves")]
    TooManyMoves,
    #[serde(rename = "not_an_agent_pane")]
    NotAnAgentPane,
    #[serde(rename = "no_repository")]
    NoRepository,
    #[serde(rename = "detached_head")]
    DetachedHead,
    #[serde(rename = "no_commits")]
    NoCommits,
    #[serde(rename = "git_busy")]
    GitBusy,
    #[serde(rename = "conflicts")]
    Conflicts,
    #[serde(rename = "nested_repository")]
    NestedRepository,
    #[serde(rename = "submodule_unpushed")]
    SubmoduleUnpushed,
    #[serde(rename = "lfs_unpushed")]
    LfsUnpushed,
    #[serde(rename = "too_large")]
    TooLarge,
    #[serde(rename = "turn_running")]
    TurnRunning,
    #[serde(rename = "owns_task")]
    OwnsTask,
    #[serde(rename = "has_helpers")]
    HasHelpers,
    #[serde(rename = "changed_since_prepare")]
    ChangedSincePrepare,
    #[serde(rename = "already_moving")]
    AlreadyMoving,
    #[serde(rename = "already_moved")]
    AlreadyMoved,
    #[serde(rename = "lease_running")]
    LeaseRunning,
    #[serde(rename = "clone_failed")]
    CloneFailed,
    #[serde(rename = "push_failed")]
    PushFailed,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MoveWarningKind {
    #[serde(rename = "folder_shared")]
    FolderShared,
    #[serde(rename = "model_not_offered")]
    ModelNotOffered,
    #[serde(rename = "effort_not_offered")]
    EffortNotOffered,
    #[serde(rename = "mode_not_carried")]
    ModeNotCarried,
    #[serde(rename = "worktree_untrusted")]
    WorktreeUntrusted,
    #[serde(rename = "branch_in_use")]
    BranchInUse,
    #[serde(rename = "lfs_pointers")]
    LfsPointers,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MoveArtifactKind {
    #[serde(rename = "git")]
    Git,
    #[serde(rename = "transcript")]
    Transcript,
    #[serde(rename = "native")]
    Native,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MovePhase {
    #[serde(rename = "stopping")]
    Stopping,
    #[serde(rename = "packing")]
    Packing,
    #[serde(rename = "sending")]
    Sending,
    #[serde(rename = "cloning")]
    Cloning,
    #[serde(rename = "unpacking")]
    Unpacking,
    #[serde(rename = "starting")]
    Starting,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MoveContinuation {
    #[serde(rename = "native")]
    Native,
    #[serde(rename = "package")]
    Package,
    /// A value this build does not know (ADR 0161).
    #[cfg(feature = "open-enums")]
    #[serde(other, skip_serializing)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MovePeer {
    #[serde(rename = "engineId")]
    pub engine_id: Id,
    #[serde(rename = "name")]
    pub name: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveFileList {
    #[serde(rename = "names")]
    pub names: Vec<String>,
    #[serde(rename = "count")]
    pub count: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveLeftBehind {
    #[serde(rename = "ignored")]
    pub ignored: u32,
    #[serde(rename = "large")]
    pub large: MoveFileList,
    #[serde(rename = "secret")]
    pub secret: MoveFileList,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveFinding {
    #[serde(rename = "reason")]
    pub reason: MoveRefusal,
    #[serde(rename = "subject", skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(rename = "size", skip_serializing_if = "Option::is_none")]
    pub size: Option<Decimal>,
    #[serde(rename = "limit", skip_serializing_if = "Option::is_none")]
    pub limit: Option<Decimal>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveWarning {
    #[serde(rename = "kind")]
    pub kind: MoveWarningKind,
    #[serde(rename = "subject", skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(rename = "original", skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveSummary {
    #[serde(rename = "branch")]
    pub branch: String,
    #[serde(rename = "head")]
    pub head: String,
    #[serde(rename = "repoKey")]
    pub repo_key: String,
    #[serde(rename = "origin", skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(rename = "subfolder", skip_serializing_if = "Option::is_none")]
    pub subfolder: Option<String>,
    #[serde(rename = "changedFiles")]
    pub changed_files: u32,
    #[serde(rename = "newFiles")]
    pub new_files: u32,
    #[serde(rename = "leftBehind")]
    pub left_behind: MoveLeftBehind,
    #[serde(rename = "estimatedBytes")]
    pub estimated_bytes: Decimal,
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(rename = "effort", skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(rename = "mode", skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(rename = "turnRunning")]
    pub turn_running: bool,
    #[serde(rename = "nativeLikely")]
    pub native_likely: bool,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveWorkspace {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "folder")]
    pub folder: String,
    #[serde(rename = "trust")]
    pub trust: ProjectTrust,
    #[serde(rename = "harness")]
    pub harness: HarnessSetupState,
    #[serde(rename = "origin", skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(rename = "arrivesOn", skip_serializing_if = "Option::is_none")]
    pub arrives_on: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveArtifact {
    #[serde(rename = "kind")]
    pub kind: MoveArtifactKind,
    #[serde(rename = "bytes")]
    pub bytes: Decimal,
    #[serde(rename = "sha256")]
    pub sha256: MoveHash,
    #[serde(rename = "parts")]
    pub parts: u32,
    #[serde(rename = "partHashes")]
    pub part_hashes: Vec<MoveHash>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MovePaneSpec {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(rename = "effort", skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(rename = "mode", skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveManifest {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "repoKey")]
    pub repo_key: String,
    #[serde(rename = "origin")]
    pub origin: String,
    #[serde(rename = "branch")]
    pub branch: String,
    #[serde(rename = "head")]
    pub head: String,
    #[serde(rename = "subfolder", skip_serializing_if = "Option::is_none")]
    pub subfolder: Option<String>,
    #[serde(rename = "artifacts")]
    pub artifacts: Vec<MoveArtifact>,
    #[serde(rename = "pane")]
    pub pane: MovePaneSpec,
    #[serde(rename = "harnessVersion", skip_serializing_if = "Option::is_none")]
    pub harness_version: Option<String>,
    #[serde(rename = "harnessFingerprint", skip_serializing_if = "Option::is_none")]
    pub harness_fingerprint: Option<String>,
    #[serde(rename = "leftBehind")]
    pub left_behind: MoveLeftBehind,
    #[serde(rename = "sourceName")]
    pub source_name: String,
    #[serde(rename = "at")]
    pub at: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveMissing {
    #[serde(rename = "artifact")]
    pub artifact: MoveArtifactKind,
    #[serde(rename = "indexes")]
    pub indexes: Vec<u32>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MovePart {
    #[serde(rename = "index")]
    pub index: u32,
    #[serde(rename = "bytes")]
    pub bytes: Decimal,
    #[serde(rename = "sha256")]
    pub sha256: MoveHash,
    #[serde(rename = "data")]
    pub data: AttachmentRef,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveInfo {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "side")]
    pub side: MoveSide,
    #[serde(rename = "state")]
    pub state: MoveState,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "peer", skip_serializing_if = "Option::is_none")]
    pub peer: Option<MovePeer>,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(rename = "commitSeq", skip_serializing_if = "Option::is_none")]
    pub commit_seq: Option<Decimal>,
    #[serde(rename = "branch", skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(rename = "continuation", skip_serializing_if = "Option::is_none")]
    pub continuation: Option<MoveContinuation>,
    #[serde(rename = "manifest", skip_serializing_if = "Option::is_none")]
    pub manifest: Option<MoveManifest>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneSizedBy {
    #[serde(rename = "deviceId")]
    pub device_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "since")]
    pub since: String,
    #[serde(rename = "cols")]
    pub cols: u32,
    #[serde(rename = "rows")]
    pub rows: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneSizeClaimParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "cols")]
    pub cols: u32,
    #[serde(rename = "rows")]
    pub rows: u32,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneSizeClaimResult {
    #[serde(rename = "cols")]
    pub cols: u32,
    #[serde(rename = "rows")]
    pub rows: u32,
    #[serde(rename = "sizedBy")]
    pub sized_by: PaneSizedBy,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneSizeReleaseParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneSizeReleaseResult {
    #[serde(rename = "cols")]
    pub cols: u32,
    #[serde(rename = "rows")]
    pub rows: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneMove {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "state")]
    pub state: MoveState,
    #[serde(rename = "peer")]
    pub peer: MovePeer,
    #[serde(rename = "at", skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(rename = "warnings", skip_serializing_if = "Option::is_none")]
    pub warnings: Option<Vec<MoveWarning>>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PaneArrival {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "peer")]
    pub peer: MovePeer,
    #[serde(rename = "at", skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(rename = "continuation")]
    pub continuation: MoveContinuation,
    #[serde(rename = "warnings", skip_serializing_if = "Option::is_none")]
    pub warnings: Option<Vec<MoveWarning>>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveCheckParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveCheckResult {
    #[serde(rename = "movable")]
    pub movable: bool,
    #[serde(rename = "refusals")]
    pub refusals: Vec<MoveFinding>,
    #[serde(rename = "warnings")]
    pub warnings: Vec<MoveWarning>,
    #[serde(rename = "summary", skip_serializing_if = "Option::is_none")]
    pub summary: Option<MoveSummary>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveTargetCheckParams {
    #[serde(rename = "repoKey")]
    pub repo_key: String,
    #[serde(rename = "origin")]
    pub origin: String,
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "estimatedBytes")]
    pub estimated_bytes: Decimal,
    #[serde(rename = "branch", skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(rename = "head", skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(rename = "moveId", skip_serializing_if = "Option::is_none")]
    pub move_id: Option<Id>,
    #[serde(rename = "sourceEngineId", skip_serializing_if = "Option::is_none")]
    pub source_engine_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveTargetCheckResult {
    #[serde(rename = "ready")]
    pub ready: bool,
    #[serde(rename = "refusals")]
    pub refusals: Vec<MoveFinding>,
    #[serde(rename = "workspaces")]
    pub workspaces: Vec<MoveWorkspace>,
    #[serde(rename = "otherOrigins")]
    pub other_origins: Vec<MoveWorkspace>,
    #[serde(rename = "moveBack", skip_serializing_if = "Option::is_none")]
    pub move_back: Option<bool>,
    #[serde(rename = "cloneable", skip_serializing_if = "Option::is_none")]
    pub cloneable: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MovePrepareParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "peer")]
    pub peer: MovePeer,
    #[serde(rename = "stopTurn", skip_serializing_if = "Option::is_none")]
    pub stop_turn: Option<bool>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MovePrepareResult {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "state")]
    pub state: MoveState,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MovePartGetParams {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "artifact")]
    pub artifact: MoveArtifactKind,
    #[serde(rename = "index")]
    pub index: u32,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveReceiveParams {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "manifest")]
    pub manifest: MoveManifest,
    #[serde(rename = "peer")]
    pub peer: MovePeer,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "clone", skip_serializing_if = "Option::is_none")]
    pub clone: Option<bool>,
    #[serde(
        rename = "confirmSameRepository",
        skip_serializing_if = "Option::is_none"
    )]
    pub confirm_same_repository: Option<bool>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveReceiveResult {
    #[serde(rename = "state")]
    pub state: MoveState,
    #[serde(rename = "missing")]
    pub missing: Vec<MoveMissing>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MovePartPutParams {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "artifact")]
    pub artifact: MoveArtifactKind,
    #[serde(rename = "index")]
    pub index: u32,
    #[serde(rename = "sha256")]
    pub sha256: MoveHash,
    #[serde(rename = "data")]
    pub data: AttachmentRef,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MovePartPutResult {
    #[serde(rename = "received")]
    pub received: u32,
    #[serde(rename = "missing")]
    pub missing: Vec<MoveMissing>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveMaterializeParams {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "trustWorktree", skip_serializing_if = "Option::is_none")]
    pub trust_worktree: Option<bool>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveStateResult {
    #[serde(rename = "state")]
    pub state: MoveState,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveCommitParams {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveStartParams {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "commitSeq")]
    pub commit_seq: Decimal,
    #[serde(rename = "continue")]
    pub r#continue: bool,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveCancelParams {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "targetCancelled", skip_serializing_if = "Option::is_none")]
    pub target_cancelled: Option<bool>,
    #[serde(rename = "force", skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MovePushParams {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MovePushResult {
    #[serde(rename = "branch")]
    pub branch: String,
    #[serde(rename = "head")]
    pub head: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveWorktreeCleanParams {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "idempotencyKey")]
    pub idempotency_key: Id,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveWorktreeCleanResult {
    #[serde(rename = "cleaned")]
    pub cleaned: bool,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveStatusParams {
    #[serde(rename = "moveId", skip_serializing_if = "Option::is_none")]
    pub move_id: Option<Id>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveStatusResult {
    #[serde(rename = "moves")]
    pub moves: Vec<MoveInfo>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveUpdatedEvent {
    #[serde(rename = "eventId")]
    pub event_id: Decimal,
    #[serde(rename = "at")]
    pub at: String,
    #[serde(rename = "actor", skip_serializing_if = "Option::is_none")]
    pub actor: Option<Actor>,
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "side")]
    pub side: MoveSide,
    #[serde(rename = "state")]
    pub state: MoveState,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "peer", skip_serializing_if = "Option::is_none")]
    pub peer: Option<MovePeer>,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(rename = "manifest", skip_serializing_if = "Option::is_none")]
    pub manifest: Option<MoveManifest>,
    #[serde(rename = "warnings", skip_serializing_if = "Option::is_none")]
    pub warnings: Option<Vec<MoveWarning>>,
    #[serde(rename = "continuation", skip_serializing_if = "Option::is_none")]
    pub continuation: Option<MoveContinuation>,
    #[serde(rename = "commitSeq", skip_serializing_if = "Option::is_none")]
    pub commit_seq: Option<Decimal>,
    #[serde(rename = "branch", skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MoveProgressEvent {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "phase")]
    pub phase: MovePhase,
    #[serde(rename = "done")]
    pub done: u32,
    #[serde(rename = "total")]
    pub total: u32,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "method", content = "params")]
// A request is parsed, dispatched and dropped; one large method (`move.receive` carries a manifest) is not worth a box on every other.
#[allow(clippy::large_enum_variant)]
pub enum Request {
    #[serde(rename = "hello")]
    Hello(HelloParams),
    #[serde(rename = "state.snapshot")]
    StateSnapshot(StateSnapshotParams),
    #[serde(rename = "events.subscribe")]
    EventsSubscribe(EventsSubscribeParams),
    #[serde(rename = "workspace.list")]
    WorkspaceList(WorkspaceListParams),
    #[serde(rename = "workspace.create")]
    WorkspaceCreate(WorkspaceCreateParams),
    #[serde(rename = "workspace.rename")]
    WorkspaceRename(WorkspaceRenameParams),
    #[serde(rename = "workspace.layout.set")]
    WorkspaceLayoutSet(WorkspaceLayoutSetParams),
    #[serde(rename = "workspace.close")]
    WorkspaceClose(WorkspaceCloseParams),
    #[serde(rename = "workspace.focus")]
    WorkspaceFocus(WorkspaceFocusParams),
    #[serde(rename = "pane.create")]
    PaneCreate(PaneCreateParams),
    #[serde(rename = "pane.role.set")]
    PaneRoleSet(PaneRoleSetParams),
    #[serde(rename = "pane.close")]
    PaneClose(PaneCloseParams),
    #[serde(rename = "pane.focus")]
    PaneFocus(PaneFocusParams),
    #[serde(rename = "pane.rename")]
    PaneRename(PaneRenameParams),
    #[serde(rename = "pane.size.claim")]
    PaneSizeClaim(PaneSizeClaimParams),
    #[serde(rename = "pane.size.release")]
    PaneSizeRelease(PaneSizeReleaseParams),
    #[serde(rename = "pane.resize")]
    PaneResize(PaneResizeParams),
    #[serde(rename = "pane.input")]
    PaneInput(PaneInputParams),
    #[serde(rename = "pane.stream.subscribe")]
    PaneStreamSubscribe(PaneStreamSubscribeParams),
    #[serde(rename = "pane.stream.unsubscribe")]
    PaneStreamUnsubscribe(PaneStreamUnsubscribeParams),
    #[serde(rename = "pane.record.set")]
    PaneRecordSet(PaneRecordSetParams),
    #[serde(rename = "pane.experiment.set")]
    PaneExperimentSet(PaneExperimentSetParams),
    #[serde(rename = "pane.experiment.delete")]
    PaneExperimentDelete(PaneExperimentDeleteParams),
    #[serde(rename = "pane.experiment.export")]
    PaneExperimentExport(PaneExperimentExportParams),
    #[serde(rename = "device.pair.start")]
    DevicePairStart(DevicePairStartParams),
    #[serde(rename = "device.pair.decide")]
    DevicePairDecide(DevicePairDecideParams),
    #[serde(rename = "device.list")]
    DeviceList(DeviceListParams),
    #[serde(rename = "device.revoke")]
    DeviceRevoke(DeviceRevokeParams),
    #[serde(rename = "device.notice.list")]
    DeviceNoticeList(DeviceNoticeListParams),
    #[serde(rename = "device.notice.dismiss")]
    DeviceNoticeDismiss(DeviceNoticeDismissParams),
    #[serde(rename = "device.panes.list")]
    DevicePanesList(DevicePanesListParams),
    #[serde(rename = "push.register")]
    PushRegister(PushRegisterParams),
    #[serde(rename = "push.unregister")]
    PushUnregister(PushUnregisterParams),
    #[serde(rename = "pair.begin")]
    PairBegin(PairBeginParams),
    #[serde(rename = "pair.prove")]
    PairProve(PairProveParams),
    #[serde(rename = "engine.status")]
    EngineStatus(EngineStatusParams),
    #[serde(rename = "engine.readiness")]
    EngineReadiness(EngineReadinessParams),
    #[serde(rename = "settings.get")]
    SettingsGet(SettingsGetParams),
    #[serde(rename = "settings.set")]
    SettingsSet(SettingsSetParams),
    #[serde(rename = "power.status")]
    PowerStatus(PowerStatusParams),
    #[serde(rename = "pane.prompt")]
    PanePrompt(PanePromptParams),
    #[serde(rename = "pane.view.read")]
    PaneViewRead(PaneViewReadParams),
    #[serde(rename = "pane.view.bind")]
    PaneViewBind(PaneViewBindParams),
    #[serde(rename = "pane.view.ask")]
    PaneViewAsk(PaneViewAskParams),
    #[serde(rename = "pane.view.answer")]
    PaneViewAnswer(PaneViewAnswerParams),
    #[serde(rename = "agent.message.status")]
    AgentMessageStatus(AgentMessageStatusParams),
    #[serde(rename = "pane.message.paste")]
    PaneMessagePaste(PaneMessagePasteParams),
    #[serde(rename = "pane.message.dismiss")]
    PaneMessageDismiss(PaneMessageDismissParams),
    #[serde(rename = "pane.view.say")]
    PaneViewSay(PaneViewSayParams),
    #[serde(rename = "agent.list")]
    AgentList(AgentListParams),
    #[serde(rename = "agent.message")]
    AgentMessage(AgentMessageParams),
    #[serde(rename = "agent.report_problem")]
    AgentReportProblem(AgentReportProblemParams),
    #[serde(rename = "agent.pane.open")]
    AgentPaneOpen(AgentPaneOpenParams),
    #[serde(rename = "pane.queue.list")]
    PaneQueueList(PaneQueueListParams),
    #[serde(rename = "pane.queue.remove")]
    PaneQueueRemove(PaneQueueRemoveParams),
    #[serde(rename = "pane.cancel")]
    PaneCancel(PaneCancelParams),
    #[serde(rename = "pane.permission.answer")]
    PanePermissionAnswer(PanePermissionAnswerParams),
    #[serde(rename = "pane.elicitation.answer")]
    PaneElicitationAnswer(PaneElicitationAnswerParams),
    #[serde(rename = "pane.config.set")]
    PaneConfigSet(PaneConfigSetParams),
    #[serde(rename = "pane.harness.switch")]
    PaneHarnessSwitch(PaneHarnessSwitchParams),
    #[serde(rename = "pane.session.reset")]
    PaneSessionReset(PaneSessionResetParams),
    #[serde(rename = "pane.auth.start")]
    PaneAuthStart(PaneAuthStartParams),
    #[serde(rename = "pane.auth.cancel")]
    PaneAuthCancel(PaneAuthCancelParams),
    #[serde(rename = "pane.auth.logout")]
    PaneAuthLogout(PaneAuthLogoutParams),
    #[serde(rename = "pane.transcript")]
    PaneTranscript(PaneTranscriptParams),
    #[serde(rename = "pane.draft")]
    PaneDraft(PaneDraftParams),
    #[serde(rename = "harness.list")]
    HarnessList(HarnessListParams),
    #[serde(rename = "harness.custom.list")]
    HarnessCustomList(HarnessCustomListParams),
    #[serde(rename = "harness.custom.create")]
    HarnessCustomCreate(HarnessCustomCreateParams),
    #[serde(rename = "harness.custom.update")]
    HarnessCustomUpdate(HarnessCustomUpdateParams),
    #[serde(rename = "harness.custom.remove")]
    HarnessCustomRemove(HarnessCustomRemoveParams),
    #[serde(rename = "pane.commands.list")]
    PaneCommandsList(PaneCommandsListParams),
    #[serde(rename = "skills.list")]
    SkillsList(SkillsListParams),
    #[serde(rename = "skills.read")]
    SkillsRead(SkillsReadParams),
    #[serde(rename = "skills.create")]
    SkillsCreate(SkillsCreateParams),
    #[serde(rename = "skills.update")]
    SkillsUpdate(SkillsUpdateParams),
    #[serde(rename = "skills.delete")]
    SkillsDelete(SkillsDeleteParams),
    #[serde(rename = "model.list")]
    ModelList(ModelListParams),
    #[serde(rename = "pane.queue.resume")]
    PaneQueueResume(PaneQueueResumeParams),
    #[serde(rename = "task.create")]
    TaskCreate(TaskCreateParams),
    #[serde(rename = "task.next")]
    TaskNext(TaskNextParams),
    #[serde(rename = "task.show")]
    TaskShow(TaskShowParams),
    #[serde(rename = "task.list")]
    TaskList(TaskListParams),
    #[serde(rename = "task.comments")]
    TaskComments(TaskCommentsParams),
    #[serde(rename = "task.update")]
    TaskUpdate(TaskUpdateParams),
    #[serde(rename = "task.comment")]
    TaskComment(TaskCommentParams),
    #[serde(rename = "task.subitem.add")]
    TaskSubitemAdd(TaskSubitemAddParams),
    #[serde(rename = "task.subitem.done")]
    TaskSubitemDone(TaskSubitemDoneParams),
    #[serde(rename = "task.block")]
    TaskBlock(TaskBlockParams),
    #[serde(rename = "task.release")]
    TaskRelease(TaskReleaseParams),
    #[serde(rename = "task.request_review")]
    TaskRequestReview(TaskRequestReviewParams),
    #[serde(rename = "task.complete")]
    TaskComplete(TaskCompleteParams),
    #[serde(rename = "task.dispatch")]
    TaskDispatch(TaskDispatchParams),
    #[serde(rename = "task.unblock")]
    TaskUnblock(TaskUnblockParams),
    #[serde(rename = "task.move")]
    TaskMove(TaskMoveParams),
    #[serde(rename = "task.worktree.clean")]
    TaskWorktreeClean(TaskWorktreeCleanParams),
    #[serde(rename = "loop.set")]
    LoopSet(LoopSetParams),
    #[serde(rename = "usage.list")]
    UsageList(UsageListParams),
    #[serde(rename = "usage.refresh")]
    UsageRefresh(UsageRefreshParams),
    #[serde(rename = "file.open")]
    FileOpen(FileOpenParams),
    #[serde(rename = "file.read")]
    FileRead(FileReadParams),
    #[serde(rename = "file.write")]
    FileWrite(FileWriteParams),
    #[serde(rename = "file.save")]
    FileSave(FileSaveParams),
    #[serde(rename = "file.watch")]
    FileWatch(FileWatchParams),
    #[serde(rename = "file.history")]
    FileHistory(FileHistoryParams),
    #[serde(rename = "file.revert")]
    FileRevert(FileRevertParams),
    #[serde(rename = "file.undo")]
    FileUndo(FileUndoParams),
    #[serde(rename = "file.redo")]
    FileRedo(FileUndoParams),
    #[serde(rename = "file.search")]
    FileSearch(FileSearchParams),
    #[serde(rename = "file.find")]
    FileFind(FileFindParams),
    #[serde(rename = "file.replace")]
    FileReplace(FileReplaceParams),
    #[serde(rename = "file.symbols")]
    FileSymbols(FileSymbolsParams),
    #[serde(rename = "file.definition")]
    FileDefinition(FilePositionParams),
    #[serde(rename = "file.references")]
    FileReferences(FilePositionParams),
    #[serde(rename = "file.diagnostics")]
    FileDiagnostics(FileDiagnosticsParams),
    #[serde(rename = "file.diff")]
    FileDiff(FileDiffParams),
    #[serde(rename = "file.format")]
    FileFormat(FileFormatParams),
    #[serde(rename = "project.tree.list")]
    ProjectTreeList(ProjectTreeListParams),
    #[serde(rename = "project.tree.watch")]
    ProjectTreeWatch(ProjectTreeWatchParams),
    #[serde(rename = "folder.list")]
    FolderList(FolderListParams),
    #[serde(rename = "project.folder.create")]
    ProjectFolderCreate(ProjectFolderCreateParams),
    #[serde(rename = "project.entry.create")]
    ProjectEntryCreate(ProjectEntryCreateParams),
    #[serde(rename = "project.entry.rename")]
    ProjectEntryRename(ProjectEntryRenameParams),
    #[serde(rename = "project.entry.delete")]
    ProjectEntryDelete(ProjectEntryDeleteParams),
    #[serde(rename = "editor.tabs.list")]
    EditorTabsList(EditorTabsListParams),
    #[serde(rename = "editor.tabs.move")]
    EditorTabsMove(EditorTabsMoveParams),
    #[serde(rename = "editor.review.accept")]
    EditorReviewAccept(EditorReviewParams),
    #[serde(rename = "editor.review.reject")]
    EditorReviewReject(EditorReviewParams),
    #[serde(rename = "editor.review.comment")]
    EditorReviewComment(EditorReviewCommentParams),
    #[serde(rename = "project.trust.set")]
    ProjectTrustSet(ProjectTrustSetParams),
    #[serde(rename = "lsp.status")]
    LspStatus(LspStatusParams),
    #[serde(rename = "servers.local.list")]
    ServersLocalList(ServersLocalListParams),
    #[serde(rename = "web.open")]
    WebOpen(WebOpenParams),
    #[serde(rename = "web.navigate")]
    WebNavigate(WebNavigateParams),
    #[serde(rename = "web.snapshot")]
    WebSnapshot(WebSnapshotParams),
    #[serde(rename = "web.click")]
    WebClick(WebClickParams),
    #[serde(rename = "web.type")]
    WebType(WebTypeParams),
    #[serde(rename = "web.press")]
    WebPress(WebPressParams),
    #[serde(rename = "web.hover")]
    WebHover(WebHoverParams),
    #[serde(rename = "web.select")]
    WebSelect(WebSelectParams),
    #[serde(rename = "web.scroll")]
    WebScroll(WebScrollParams),
    #[serde(rename = "web.wait")]
    WebWait(WebWaitParams),
    #[serde(rename = "web.evaluate")]
    WebEvaluate(WebEvaluateParams),
    #[serde(rename = "web.screenshot")]
    WebScreenshot(WebScreenshotParams),
    #[serde(rename = "web.read")]
    WebRead(WebReadParams),
    #[serde(rename = "web.console")]
    WebConsole(WebConsoleParams),
    #[serde(rename = "web.network")]
    WebNetwork(WebNetworkParams),
    #[serde(rename = "web.resize")]
    WebResize(WebResizeParams),
    #[serde(rename = "web.close")]
    WebClose(WebCloseParams),
    #[serde(rename = "web.command")]
    WebCommand(WebCommandParams),
    #[serde(rename = "web.host.navigated")]
    WebHostNavigated(WebHostNavigatedParams),
    #[serde(rename = "web.host.console_counts")]
    WebHostConsoleCounts(WebHostConsoleCountsParams),
    #[serde(rename = "writing.section.list")]
    WritingSectionList(WritingSectionListParams),
    #[serde(rename = "writing.document.create")]
    WritingDocumentCreate(WritingDocumentCreateParams),
    #[serde(rename = "writing.document.open")]
    WritingDocumentOpen(WritingDocumentOpenParams),
    #[serde(rename = "writing.structure")]
    WritingStructure(WritingStructureParams),
    #[serde(rename = "writing.format")]
    WritingFormat(WritingFormatParams),
    #[serde(rename = "writing.asset.read")]
    WritingAssetRead(WritingAssetReadParams),
    #[serde(rename = "writing.preferences.set")]
    WritingPreferencesSet(WritingPreferencesParams),
    #[serde(rename = "writing.variant.request")]
    WritingVariantRequest(WritingVariantRequestParams),
    #[serde(rename = "writing.variant.add")]
    WritingVariantAdd(WritingVariantAddParams),
    #[serde(rename = "writing.variant.select")]
    WritingVariantSelect(WritingVariantSelectParams),
    #[serde(rename = "writing.variant.remove")]
    WritingVariantRemove(WritingVariantRemoveParams),
    #[serde(rename = "writing.beat.list")]
    WritingBeatList(WritingBeatListParams),
    #[serde(rename = "writing.beat.put")]
    WritingBeatPut(WritingBeatPutParams),
    #[serde(rename = "writing.beat.delete")]
    WritingBeatDelete(WritingBeatDeleteParams),
    #[serde(rename = "pane.experiment.hook")]
    PaneExperimentHook(PaneExperimentHookParams),
    #[serde(rename = "ink.recognize")]
    InkRecognize(InkRecognizeParams),
    #[serde(rename = "avatar.list")]
    AvatarList(AvatarListParams),
    #[serde(rename = "avatar.create")]
    AvatarCreate(AvatarCreateParams),
    #[serde(rename = "avatar.rename")]
    AvatarRename(AvatarRenameParams),
    #[serde(rename = "avatar.delete")]
    AvatarDelete(AvatarDeleteParams),
    #[serde(rename = "avatar.assign")]
    AvatarAssign(AvatarAssignParams),
    #[serde(rename = "avatar.build")]
    AvatarBuild(AvatarBuildParams),
    #[serde(rename = "avatar.providers")]
    AvatarProviders(AvatarProvidersParams),
    #[serde(rename = "avatar.provider.key.set")]
    AvatarProviderKeySet(AvatarProviderKeySetParams),
    #[serde(rename = "avatar.provider.key.clear")]
    AvatarProviderKeyClear(AvatarProviderKeyClearParams),
    #[serde(rename = "avatar.package.read")]
    AvatarPackageRead(AvatarPackageReadParams),
    #[serde(rename = "avatar.models.status")]
    AvatarModelsStatus(AvatarModelsStatusParams),
    #[serde(rename = "avatar.models.install")]
    AvatarModelsInstall(AvatarModelsInstallParams),
    #[serde(rename = "move.check")]
    MoveCheck(MoveCheckParams),
    #[serde(rename = "move.target.check")]
    MoveTargetCheck(MoveTargetCheckParams),
    #[serde(rename = "move.prepare")]
    MovePrepare(MovePrepareParams),
    #[serde(rename = "move.part.get")]
    MovePartGet(MovePartGetParams),
    #[serde(rename = "move.receive")]
    MoveReceive(MoveReceiveParams),
    #[serde(rename = "move.part.put")]
    MovePartPut(MovePartPutParams),
    #[serde(rename = "move.materialize")]
    MoveMaterialize(MoveMaterializeParams),
    #[serde(rename = "move.commit")]
    MoveCommit(MoveCommitParams),
    #[serde(rename = "move.start")]
    MoveStart(MoveStartParams),
    #[serde(rename = "move.cancel")]
    MoveCancel(MoveCancelParams),
    #[serde(rename = "move.push")]
    MovePush(MovePushParams),
    #[serde(rename = "move.worktree.clean")]
    MoveWorktreeClean(MoveWorktreeCleanParams),
    #[serde(rename = "move.status")]
    MoveStatus(MoveStatusParams),
    #[serde(rename = "avatar.frames.generate")]
    AvatarFramesGenerate(AvatarFramesGenerateParams),
}
pub const METHODS: &[(&str, &str, &str, bool)] = &[
    ("hello", "HelloParams", "Welcome", false),
    (
        "state.snapshot",
        "StateSnapshotParams",
        "StateSnapshotResult",
        false,
    ),
    (
        "events.subscribe",
        "EventsSubscribeParams",
        "EventsSubscribeResult",
        false,
    ),
    (
        "workspace.list",
        "WorkspaceListParams",
        "WorkspaceListResult",
        false,
    ),
    (
        "workspace.create",
        "WorkspaceCreateParams",
        "WorkspaceCreateResult",
        true,
    ),
    (
        "workspace.rename",
        "WorkspaceRenameParams",
        "WorkspaceRenameResult",
        true,
    ),
    (
        "workspace.layout.set",
        "WorkspaceLayoutSetParams",
        "WorkspaceLayoutSetResult",
        true,
    ),
    (
        "workspace.close",
        "WorkspaceCloseParams",
        "WorkspaceCloseResult",
        true,
    ),
    (
        "workspace.focus",
        "WorkspaceFocusParams",
        "WorkspaceFocusResult",
        true,
    ),
    ("pane.create", "PaneCreateParams", "PaneCreateResult", true),
    (
        "pane.role.set",
        "PaneRoleSetParams",
        "PaneRoleSetResult",
        true,
    ),
    ("pane.close", "PaneCloseParams", "PaneCloseResult", true),
    ("pane.focus", "PaneFocusParams", "PaneFocusResult", true),
    ("pane.rename", "PaneRenameParams", "PaneRenameResult", true),
    (
        "pane.size.claim",
        "PaneSizeClaimParams",
        "PaneSizeClaimResult",
        true,
    ),
    (
        "pane.size.release",
        "PaneSizeReleaseParams",
        "PaneSizeReleaseResult",
        true,
    ),
    ("pane.resize", "PaneResizeParams", "PaneResizeResult", true),
    ("pane.input", "PaneInputParams", "PaneInputResult", true),
    (
        "pane.stream.subscribe",
        "PaneStreamSubscribeParams",
        "StreamInfo",
        false,
    ),
    (
        "pane.stream.unsubscribe",
        "PaneStreamUnsubscribeParams",
        "Empty",
        false,
    ),
    (
        "pane.record.set",
        "PaneRecordSetParams",
        "PaneRecordSetResult",
        true,
    ),
    (
        "pane.experiment.set",
        "PaneExperimentSetParams",
        "PaneExperimentSetResult",
        true,
    ),
    (
        "pane.experiment.delete",
        "PaneExperimentDeleteParams",
        "PaneExperimentDeleteResult",
        true,
    ),
    (
        "pane.experiment.export",
        "PaneExperimentExportParams",
        "PaneExperimentExportResult",
        true,
    ),
    (
        "device.pair.start",
        "DevicePairStartParams",
        "DevicePairStartResult",
        true,
    ),
    (
        "device.pair.decide",
        "DevicePairDecideParams",
        "DevicePairDecideResult",
        true,
    ),
    ("device.list", "DeviceListParams", "DeviceListResult", false),
    (
        "device.revoke",
        "DeviceRevokeParams",
        "DeviceRevokeResult",
        true,
    ),
    (
        "device.notice.list",
        "DeviceNoticeListParams",
        "DeviceNoticeListResult",
        false,
    ),
    (
        "device.notice.dismiss",
        "DeviceNoticeDismissParams",
        "DeviceNoticeDismissResult",
        true,
    ),
    (
        "device.panes.list",
        "DevicePanesListParams",
        "DevicePanesListResult",
        false,
    ),
    (
        "push.register",
        "PushRegisterParams",
        "PushRegisterResult",
        true,
    ),
    (
        "push.unregister",
        "PushUnregisterParams",
        "PushUnregisterResult",
        true,
    ),
    ("pair.begin", "PairBeginParams", "PairBeginResult", true),
    ("pair.prove", "PairProveParams", "PairProveResult", true),
    (
        "engine.status",
        "EngineStatusParams",
        "EngineStatusResult",
        false,
    ),
    (
        "engine.readiness",
        "EngineReadinessParams",
        "EngineReadinessResult",
        false,
    ),
    (
        "settings.get",
        "SettingsGetParams",
        "SettingsGetResult",
        false,
    ),
    (
        "settings.set",
        "SettingsSetParams",
        "SettingsSetResult",
        true,
    ),
    ("power.status", "PowerStatusParams", "PowerStatus", false),
    ("pane.prompt", "PanePromptParams", "PanePromptResult", true),
    (
        "pane.view.read",
        "PaneViewReadParams",
        "PaneViewPage",
        false,
    ),
    (
        "pane.view.bind",
        "PaneViewBindParams",
        "PaneViewBindResult",
        false,
    ),
    (
        "pane.view.ask",
        "PaneViewAskParams",
        "PaneViewAskResult",
        false,
    ),
    (
        "pane.view.answer",
        "PaneViewAnswerParams",
        "PaneInputResult",
        true,
    ),
    (
        "agent.message.status",
        "AgentMessageStatusParams",
        "AgentMessageStatusResult",
        false,
    ),
    (
        "pane.message.paste",
        "PaneMessagePasteParams",
        "PaneMessagePasteResult",
        true,
    ),
    (
        "pane.message.dismiss",
        "PaneMessageDismissParams",
        "PaneMessageDismissResult",
        true,
    ),
    (
        "pane.view.say",
        "PaneViewSayParams",
        "PaneViewSayResult",
        true,
    ),
    ("agent.list", "AgentListParams", "AgentListResult", false),
    (
        "agent.message",
        "AgentMessageParams",
        "AgentMessageResult",
        true,
    ),
    (
        "agent.report_problem",
        "AgentReportProblemParams",
        "AgentReportProblemResult",
        true,
    ),
    (
        "agent.pane.open",
        "AgentPaneOpenParams",
        "AgentPaneOpenResult",
        true,
    ),
    (
        "pane.queue.list",
        "PaneQueueListParams",
        "PaneQueueListResult",
        false,
    ),
    (
        "pane.queue.remove",
        "PaneQueueRemoveParams",
        "PaneQueueRemoveResult",
        true,
    ),
    ("pane.cancel", "PaneCancelParams", "PaneCancelResult", true),
    (
        "pane.permission.answer",
        "PanePermissionAnswerParams",
        "PanePermissionAnswerResult",
        true,
    ),
    (
        "pane.elicitation.answer",
        "PaneElicitationAnswerParams",
        "PaneElicitationAnswerResult",
        true,
    ),
    (
        "pane.config.set",
        "PaneConfigSetParams",
        "PaneConfigSetResult",
        true,
    ),
    (
        "pane.harness.switch",
        "PaneHarnessSwitchParams",
        "PaneHarnessSwitchResult",
        true,
    ),
    (
        "pane.session.reset",
        "PaneSessionResetParams",
        "PaneSessionResetResult",
        true,
    ),
    (
        "pane.auth.start",
        "PaneAuthStartParams",
        "PaneAuthStartResult",
        true,
    ),
    (
        "pane.auth.cancel",
        "PaneAuthCancelParams",
        "PaneAuthCancelResult",
        true,
    ),
    (
        "pane.auth.logout",
        "PaneAuthLogoutParams",
        "PaneAuthLogoutResult",
        true,
    ),
    (
        "pane.transcript",
        "PaneTranscriptParams",
        "PaneTranscriptResult",
        false,
    ),
    ("pane.draft", "PaneDraftParams", "PaneDraftResult", true),
    (
        "harness.list",
        "HarnessListParams",
        "HarnessListResult",
        false,
    ),
    (
        "harness.custom.list",
        "HarnessCustomListParams",
        "HarnessCustomListResult",
        false,
    ),
    (
        "harness.custom.create",
        "HarnessCustomCreateParams",
        "HarnessCustomMutationResult",
        true,
    ),
    (
        "harness.custom.update",
        "HarnessCustomUpdateParams",
        "HarnessCustomMutationResult",
        true,
    ),
    (
        "harness.custom.remove",
        "HarnessCustomRemoveParams",
        "HarnessCustomRemoveResult",
        true,
    ),
    (
        "pane.commands.list",
        "PaneCommandsListParams",
        "PaneCommandsListResult",
        false,
    ),
    ("skills.list", "SkillsListParams", "SkillsListResult", false),
    ("skills.read", "SkillsReadParams", "SkillsReadResult", false),
    (
        "skills.create",
        "SkillsCreateParams",
        "SkillMutationResult",
        true,
    ),
    (
        "skills.update",
        "SkillsUpdateParams",
        "SkillMutationResult",
        true,
    ),
    (
        "skills.delete",
        "SkillsDeleteParams",
        "SkillsDeleteResult",
        true,
    ),
    ("model.list", "ModelListParams", "ModelListResult", false),
    (
        "pane.queue.resume",
        "PaneQueueResumeParams",
        "PaneQueueResumeResult",
        true,
    ),
    ("task.create", "TaskCreateParams", "TaskCreateResult", true),
    ("task.next", "TaskNextParams", "TaskNextResult", true),
    ("task.show", "TaskShowParams", "TaskShowResult", false),
    ("task.list", "TaskListParams", "TaskListResult", false),
    (
        "task.comments",
        "TaskCommentsParams",
        "TaskCommentsResult",
        false,
    ),
    ("task.update", "TaskUpdateParams", "TaskUpdateResult", true),
    (
        "task.comment",
        "TaskCommentParams",
        "TaskCommentResult",
        true,
    ),
    (
        "task.subitem.add",
        "TaskSubitemAddParams",
        "TaskSubitemAddResult",
        true,
    ),
    (
        "task.subitem.done",
        "TaskSubitemDoneParams",
        "TaskSubitemDoneResult",
        true,
    ),
    ("task.block", "TaskBlockParams", "TaskBlockResult", true),
    (
        "task.release",
        "TaskReleaseParams",
        "TaskReleaseResult",
        true,
    ),
    (
        "task.request_review",
        "TaskRequestReviewParams",
        "TaskRequestReviewResult",
        true,
    ),
    (
        "task.complete",
        "TaskCompleteParams",
        "TaskCompleteResult",
        true,
    ),
    (
        "task.dispatch",
        "TaskDispatchParams",
        "TaskDispatchResult",
        true,
    ),
    (
        "task.unblock",
        "TaskUnblockParams",
        "TaskUnblockResult",
        true,
    ),
    ("task.move", "TaskMoveParams", "TaskMoveResult", true),
    (
        "task.worktree.clean",
        "TaskWorktreeCleanParams",
        "TaskWorktreeCleanResult",
        true,
    ),
    ("loop.set", "LoopSetParams", "LoopSetResult", true),
    ("usage.list", "UsageListParams", "UsageListResult", false),
    (
        "usage.refresh",
        "UsageRefreshParams",
        "UsageRefreshResult",
        true,
    ),
    ("file.open", "FileOpenParams", "FileOpenResult", true),
    ("file.read", "FileReadParams", "FileReadResult", false),
    ("file.write", "FileWriteParams", "FileWriteResult", true),
    ("file.save", "FileSaveParams", "FileSaveResult", false),
    ("file.watch", "FileWatchParams", "FileWatchResult", true),
    (
        "file.history",
        "FileHistoryParams",
        "FileHistoryResult",
        false,
    ),
    ("file.revert", "FileRevertParams", "FileRevertResult", true),
    ("file.undo", "FileUndoParams", "FileUndoResult", true),
    ("file.redo", "FileUndoParams", "FileUndoResult", true),
    ("file.search", "FileSearchParams", "FileSearchResult", true),
    ("file.find", "FileFindParams", "FileFindResult", false),
    (
        "file.replace",
        "FileReplaceParams",
        "FileReplaceResult",
        true,
    ),
    (
        "file.symbols",
        "FileSymbolsParams",
        "FileSymbolsResult",
        false,
    ),
    (
        "file.definition",
        "FilePositionParams",
        "FileDefinitionResult",
        false,
    ),
    (
        "file.references",
        "FilePositionParams",
        "FileReferencesResult",
        false,
    ),
    (
        "file.diagnostics",
        "FileDiagnosticsParams",
        "FileDiagnosticsResult",
        false,
    ),
    ("file.diff", "FileDiffParams", "FileDiffResult", false),
    ("file.format", "FileFormatParams", "FileFormatResult", true),
    (
        "project.tree.list",
        "ProjectTreeListParams",
        "ProjectTreeListResult",
        false,
    ),
    (
        "project.tree.watch",
        "ProjectTreeWatchParams",
        "ProjectTreeWatchResult",
        false,
    ),
    ("folder.list", "FolderListParams", "FolderListResult", false),
    (
        "project.folder.create",
        "ProjectFolderCreateParams",
        "ProjectFolderCreateResult",
        true,
    ),
    (
        "project.entry.create",
        "ProjectEntryCreateParams",
        "ProjectEntryCreateResult",
        true,
    ),
    (
        "project.entry.rename",
        "ProjectEntryRenameParams",
        "ProjectEntryRenameResult",
        true,
    ),
    (
        "project.entry.delete",
        "ProjectEntryDeleteParams",
        "ProjectEntryDeleteResult",
        true,
    ),
    (
        "editor.tabs.list",
        "EditorTabsListParams",
        "EditorTabsListResult",
        false,
    ),
    (
        "editor.tabs.move",
        "EditorTabsMoveParams",
        "EditorTabsListResult",
        true,
    ),
    (
        "editor.review.accept",
        "EditorReviewParams",
        "EditorReviewResult",
        true,
    ),
    (
        "editor.review.reject",
        "EditorReviewParams",
        "EditorReviewResult",
        true,
    ),
    (
        "editor.review.comment",
        "EditorReviewCommentParams",
        "EditorReviewCommentResult",
        true,
    ),
    (
        "project.trust.set",
        "ProjectTrustSetParams",
        "ProjectTrustSetResult",
        true,
    ),
    ("lsp.status", "LspStatusParams", "LspStatusResult", false),
    (
        "servers.local.list",
        "ServersLocalListParams",
        "ServersLocalListResult",
        false,
    ),
    ("web.open", "WebOpenParams", "WebOpenResult", true),
    (
        "web.navigate",
        "WebNavigateParams",
        "WebNavigateResult",
        true,
    ),
    (
        "web.snapshot",
        "WebSnapshotParams",
        "WebSnapshotResult",
        false,
    ),
    ("web.click", "WebClickParams", "WebActionResult", true),
    ("web.type", "WebTypeParams", "WebActionResult", true),
    ("web.press", "WebPressParams", "WebActionResult", true),
    ("web.hover", "WebHoverParams", "WebActionResult", true),
    ("web.select", "WebSelectParams", "WebActionResult", true),
    ("web.scroll", "WebScrollParams", "WebActionResult", true),
    ("web.wait", "WebWaitParams", "WebWaitResult", false),
    (
        "web.evaluate",
        "WebEvaluateParams",
        "WebEvaluateResult",
        true,
    ),
    (
        "web.screenshot",
        "WebScreenshotParams",
        "WebScreenshotResult",
        false,
    ),
    ("web.read", "WebReadParams", "WebReadResult", false),
    ("web.console", "WebConsoleParams", "WebConsoleResult", false),
    ("web.network", "WebNetworkParams", "WebNetworkResult", false),
    ("web.resize", "WebResizeParams", "WebResizeResult", true),
    ("web.close", "WebCloseParams", "WebCloseResult", true),
    ("web.command", "WebCommandParams", "WebCommandResult", false),
    (
        "web.host.navigated",
        "WebHostNavigatedParams",
        "WebHostNavigatedResult",
        true,
    ),
    (
        "web.host.console_counts",
        "WebHostConsoleCountsParams",
        "WebHostConsoleCountsResult",
        true,
    ),
    (
        "writing.section.list",
        "WritingSectionListParams",
        "WritingSectionListResult",
        false,
    ),
    (
        "writing.document.create",
        "WritingDocumentCreateParams",
        "WritingDocumentCreateResult",
        true,
    ),
    (
        "writing.document.open",
        "WritingDocumentOpenParams",
        "WritingDocumentOpenResult",
        true,
    ),
    (
        "writing.structure",
        "WritingStructureParams",
        "WritingStructureResult",
        false,
    ),
    (
        "writing.format",
        "WritingFormatParams",
        "WritingFormatResult",
        true,
    ),
    (
        "writing.asset.read",
        "WritingAssetReadParams",
        "WritingAssetReadResult",
        false,
    ),
    (
        "writing.preferences.set",
        "WritingPreferencesParams",
        "WritingPreferencesResult",
        true,
    ),
    (
        "writing.variant.request",
        "WritingVariantRequestParams",
        "WritingVariantRequestResult",
        true,
    ),
    (
        "writing.variant.add",
        "WritingVariantAddParams",
        "WritingVariantResult",
        true,
    ),
    (
        "writing.variant.select",
        "WritingVariantSelectParams",
        "WritingVariantResult",
        true,
    ),
    (
        "writing.variant.remove",
        "WritingVariantRemoveParams",
        "WritingVariantResult",
        true,
    ),
    (
        "writing.beat.list",
        "WritingBeatListParams",
        "WritingBeatListResult",
        false,
    ),
    (
        "writing.beat.put",
        "WritingBeatPutParams",
        "WritingBeatResult",
        true,
    ),
    (
        "writing.beat.delete",
        "WritingBeatDeleteParams",
        "WritingBeatResult",
        true,
    ),
    (
        "pane.experiment.hook",
        "PaneExperimentHookParams",
        "PaneExperimentHookResult",
        true,
    ),
    (
        "ink.recognize",
        "InkRecognizeParams",
        "InkRecognizeResult",
        false,
    ),
    ("avatar.list", "AvatarListParams", "AvatarListResult", false),
    (
        "avatar.create",
        "AvatarCreateParams",
        "AvatarCreateResult",
        true,
    ),
    (
        "avatar.rename",
        "AvatarRenameParams",
        "AvatarRenameResult",
        true,
    ),
    (
        "avatar.delete",
        "AvatarDeleteParams",
        "AvatarDeleteResult",
        true,
    ),
    (
        "avatar.assign",
        "AvatarAssignParams",
        "AvatarAssignResult",
        true,
    ),
    (
        "avatar.build",
        "AvatarBuildParams",
        "AvatarBuildResult",
        true,
    ),
    (
        "avatar.providers",
        "AvatarProvidersParams",
        "AvatarProvidersResult",
        false,
    ),
    (
        "avatar.provider.key.set",
        "AvatarProviderKeySetParams",
        "AvatarProviderKeyResult",
        false,
    ),
    (
        "avatar.provider.key.clear",
        "AvatarProviderKeyClearParams",
        "AvatarProviderKeyResult",
        false,
    ),
    (
        "avatar.package.read",
        "AvatarPackageReadParams",
        "AvatarPackageReadResult",
        false,
    ),
    (
        "avatar.models.status",
        "AvatarModelsStatusParams",
        "AvatarModelsStatus",
        false,
    ),
    (
        "avatar.models.install",
        "AvatarModelsInstallParams",
        "AvatarModelsStatus",
        false,
    ),
    ("move.check", "MoveCheckParams", "MoveCheckResult", false),
    (
        "move.target.check",
        "MoveTargetCheckParams",
        "MoveTargetCheckResult",
        false,
    ),
    (
        "move.prepare",
        "MovePrepareParams",
        "MovePrepareResult",
        true,
    ),
    ("move.part.get", "MovePartGetParams", "MovePart", false),
    (
        "move.receive",
        "MoveReceiveParams",
        "MoveReceiveResult",
        true,
    ),
    (
        "move.part.put",
        "MovePartPutParams",
        "MovePartPutResult",
        true,
    ),
    (
        "move.materialize",
        "MoveMaterializeParams",
        "MoveStateResult",
        true,
    ),
    ("move.commit", "MoveCommitParams", "MoveStateResult", true),
    ("move.start", "MoveStartParams", "MoveStateResult", true),
    ("move.cancel", "MoveCancelParams", "MoveStateResult", true),
    ("move.push", "MovePushParams", "MovePushResult", true),
    (
        "move.worktree.clean",
        "MoveWorktreeCleanParams",
        "MoveWorktreeCleanResult",
        true,
    ),
    ("move.status", "MoveStatusParams", "MoveStatusResult", false),
    (
        "avatar.frames.generate",
        "AvatarFramesGenerateParams",
        "AvatarBuildResult",
        true,
    ),
];
pub const PANE_ROUTE_METHODS: &[(&str, &str)] = &[
    ("pane.role.set", "paneId"),
    ("pane.close", "paneId"),
    ("pane.focus", "paneId"),
    ("pane.rename", "paneId"),
    ("pane.size.claim", "paneId"),
    ("pane.size.release", "paneId"),
    ("pane.resize", "paneId"),
    ("pane.input", "paneId"),
    ("pane.stream.subscribe", "paneId"),
    ("pane.stream.unsubscribe", "paneId"),
    ("pane.record.set", "paneId"),
    ("pane.experiment.set", "paneId"),
    ("pane.experiment.delete", "paneId"),
    ("pane.prompt", "paneId"),
    ("pane.view.read", "paneId"),
    ("pane.view.answer", "paneId"),
    ("pane.message.paste", "paneId"),
    ("pane.message.dismiss", "paneId"),
    ("pane.view.say", "paneId"),
    ("agent.message", "targetPaneId"),
    ("pane.queue.list", "paneId"),
    ("pane.queue.remove", "paneId"),
    ("pane.cancel", "paneId"),
    ("pane.permission.answer", "paneId"),
    ("pane.elicitation.answer", "paneId"),
    ("pane.config.set", "paneId"),
    ("pane.harness.switch", "paneId"),
    ("pane.session.reset", "paneId"),
    ("pane.auth.start", "paneId"),
    ("pane.auth.cancel", "paneId"),
    ("pane.auth.logout", "paneId"),
    ("pane.transcript", "paneId"),
    ("pane.draft", "paneId"),
    ("pane.commands.list", "paneId"),
    ("model.list", "paneId"),
    ("pane.queue.resume", "paneId"),
    ("task.next", "paneId"),
    ("task.comment", "paneId"),
    ("task.subitem.add", "paneId"),
    ("task.subitem.done", "paneId"),
    ("task.block", "paneId"),
    ("task.release", "paneId"),
    ("task.request_review", "paneId"),
    ("task.complete", "paneId"),
    ("loop.set", "paneId"),
    ("editor.tabs.move", "paneId"),
    ("web.navigate", "paneId"),
    ("web.snapshot", "paneId"),
    ("web.click", "paneId"),
    ("web.type", "paneId"),
    ("web.press", "paneId"),
    ("web.hover", "paneId"),
    ("web.select", "paneId"),
    ("web.scroll", "paneId"),
    ("web.wait", "paneId"),
    ("web.evaluate", "paneId"),
    ("web.screenshot", "paneId"),
    ("web.read", "paneId"),
    ("web.console", "paneId"),
    ("web.network", "paneId"),
    ("web.resize", "paneId"),
    ("web.close", "paneId"),
    ("web.command", "paneId"),
    ("web.host.navigated", "paneId"),
    ("web.host.console_counts", "paneId"),
    ("writing.variant.request", "agentPaneId"),
    ("move.check", "paneId"),
    ("move.prepare", "paneId"),
    ("move.push", "paneId"),
];
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum EventName {
    #[serde(rename = "auth.challenge")]
    AuthChallenge,
    #[serde(rename = "state.snapshot_part")]
    StateSnapshotPart,
    #[serde(rename = "workspace.created")]
    WorkspaceCreated,
    #[serde(rename = "workspace.renamed")]
    WorkspaceRenamed,
    #[serde(rename = "workspace.layout_updated")]
    WorkspaceLayoutUpdated,
    #[serde(rename = "workspace.closed")]
    WorkspaceClosed,
    #[serde(rename = "pane.created")]
    PaneCreated,
    #[serde(rename = "pane.renamed")]
    PaneRenamed,
    #[serde(rename = "pane.closed")]
    PaneClosed,
    #[serde(rename = "pane.state_changed")]
    PaneStateChanged,
    #[serde(rename = "stream.replay_start")]
    StreamReplayStart,
    #[serde(rename = "stream.replay_done")]
    StreamReplayDone,
    #[serde(rename = "stream.resized")]
    StreamResized,
    #[serde(rename = "stream.gap")]
    StreamGap,
    #[serde(rename = "device.pair_requested")]
    DevicePairRequested,
    #[serde(rename = "device.paired")]
    DevicePaired,
    #[serde(rename = "device.revoked")]
    DeviceRevoked,
    #[serde(rename = "device.pair_tailnet_changed")]
    DevicePairTailnetChanged,
    #[serde(rename = "pair.result")]
    PairResult,
    #[serde(rename = "engine.updating")]
    EngineUpdating,
    #[serde(rename = "engine.restarted")]
    EngineRestarted,
    #[serde(rename = "engine.reachability_changed")]
    EngineReachabilityChanged,
    #[serde(rename = "ptyd.reconnected")]
    PtydReconnected,
    #[serde(rename = "ptyd.lost")]
    PtydLost,
    #[serde(rename = "pane.updated")]
    PaneUpdated,
    #[serde(rename = "settings.changed")]
    SettingsChanged,
    #[serde(rename = "power.changed")]
    PowerChanged,
    #[serde(rename = "project.trust_changed")]
    ProjectTrustChanged,
    #[serde(rename = "pane.session_started")]
    PaneSessionStarted,
    #[serde(rename = "pane.session_reset")]
    PaneSessionReset,
    #[serde(rename = "pane.turn_ended")]
    PaneTurnEnded,
    #[serde(rename = "pane.queued")]
    PaneQueued,
    #[serde(rename = "pane.permission_requested")]
    PanePermissionRequested,
    #[serde(rename = "pane.permission_answered")]
    PanePermissionAnswered,
    #[serde(rename = "pane.elicitation_requested")]
    PaneElicitationRequested,
    #[serde(rename = "pane.elicitation_answered")]
    PaneElicitationAnswered,
    #[serde(rename = "pane.config_changing")]
    PaneConfigChanging,
    #[serde(rename = "pane.config_changed")]
    PaneConfigChanged,
    #[serde(rename = "pane.harness_switch_started")]
    PaneHarnessSwitchStarted,
    #[serde(rename = "pane.harness_switch_done")]
    PaneHarnessSwitchDone,
    #[serde(rename = "pane.harness_switch_failed")]
    PaneHarnessSwitchFailed,
    #[serde(rename = "pane.config_failed")]
    PaneConfigFailed,
    #[serde(rename = "pane.session_lost")]
    PaneSessionLost,
    #[serde(rename = "pane.needs_login")]
    PaneNeedsLogin,
    #[serde(rename = "pane.auth_finished")]
    PaneAuthFinished,
    #[serde(rename = "pane.update")]
    PaneUpdate,
    #[serde(rename = "pane.message")]
    PaneMessage,
    #[serde(rename = "pane.view.changed")]
    PaneViewChanged,
    #[serde(rename = "pane.commands_changed")]
    PaneCommandsChanged,
    #[serde(rename = "skills.changed")]
    SkillsChanged,
    #[serde(rename = "attention.changed")]
    AttentionChanged,
    #[serde(rename = "pane.queue.paused")]
    PaneQueuePaused,
    #[serde(rename = "pane.queue.resumed")]
    PaneQueueResumed,
    #[serde(rename = "task.created")]
    TaskCreated,
    #[serde(rename = "task.moved")]
    TaskMoved,
    #[serde(rename = "task.claimed")]
    TaskClaimed,
    #[serde(rename = "task.released")]
    TaskReleased,
    #[serde(rename = "task.commented")]
    TaskCommented,
    #[serde(rename = "task.subitem_changed")]
    TaskSubitemChanged,
    #[serde(rename = "task.blocked")]
    TaskBlocked,
    #[serde(rename = "task.unblocked")]
    TaskUnblocked,
    #[serde(rename = "task.phrase_changed")]
    TaskPhraseChanged,
    #[serde(rename = "task.updated")]
    TaskUpdated,
    #[serde(rename = "task.attention")]
    TaskAttention,
    #[serde(rename = "loop.tick")]
    LoopTick,
    #[serde(rename = "loop.stopped")]
    LoopStopped,
    #[serde(rename = "usage.changed")]
    UsageChanged,
    #[serde(rename = "file.changed_on_disk")]
    FileChangedOnDisk,
    #[serde(rename = "file.saved")]
    FileSaved,
    #[serde(rename = "file.conflict")]
    FileConflict,
    #[serde(rename = "file.save_failed")]
    FileSaveFailed,
    #[serde(rename = "lsp.diagnostics")]
    LspDiagnostics,
    #[serde(rename = "editor.agent_cursor")]
    EditorAgentCursor,
    #[serde(rename = "editor.review_requested")]
    EditorReviewRequested,
    #[serde(rename = "project.tree_changed")]
    ProjectTreeChanged,
    #[serde(rename = "project.entry_renamed")]
    ProjectEntryRenamed,
    #[serde(rename = "editor.tabs_updated")]
    EditorTabsUpdated,
    #[serde(rename = "servers.local.changed")]
    ServersLocalChanged,
    #[serde(rename = "web.navigated")]
    WebNavigated,
    #[serde(rename = "web.console_counts")]
    WebConsoleCounts,
    #[serde(rename = "web.agent_driving")]
    WebAgentDriving,
    #[serde(rename = "writing.changed")]
    WritingChanged,
    #[serde(rename = "avatar.changed")]
    AvatarChanged,
    #[serde(rename = "avatar.build.progress")]
    AvatarBuildProgress,
    #[serde(rename = "avatar.models.changed")]
    AvatarModelsChanged,
    #[serde(rename = "avatar.models.progress")]
    AvatarModelsProgress,
    #[serde(rename = "move.updated")]
    MoveUpdated,
    #[serde(rename = "move.progress")]
    MoveProgress,
}
impl EventName {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AuthChallenge => "auth.challenge",
            Self::StateSnapshotPart => "state.snapshot_part",
            Self::WorkspaceCreated => "workspace.created",
            Self::WorkspaceRenamed => "workspace.renamed",
            Self::WorkspaceLayoutUpdated => "workspace.layout_updated",
            Self::WorkspaceClosed => "workspace.closed",
            Self::PaneCreated => "pane.created",
            Self::PaneRenamed => "pane.renamed",
            Self::PaneClosed => "pane.closed",
            Self::PaneStateChanged => "pane.state_changed",
            Self::StreamReplayStart => "stream.replay_start",
            Self::StreamReplayDone => "stream.replay_done",
            Self::StreamResized => "stream.resized",
            Self::StreamGap => "stream.gap",
            Self::DevicePairRequested => "device.pair_requested",
            Self::DevicePaired => "device.paired",
            Self::DeviceRevoked => "device.revoked",
            Self::DevicePairTailnetChanged => "device.pair_tailnet_changed",
            Self::PairResult => "pair.result",
            Self::EngineUpdating => "engine.updating",
            Self::EngineRestarted => "engine.restarted",
            Self::EngineReachabilityChanged => "engine.reachability_changed",
            Self::PtydReconnected => "ptyd.reconnected",
            Self::PtydLost => "ptyd.lost",
            Self::PaneUpdated => "pane.updated",
            Self::SettingsChanged => "settings.changed",
            Self::PowerChanged => "power.changed",
            Self::ProjectTrustChanged => "project.trust_changed",
            Self::PaneSessionStarted => "pane.session_started",
            Self::PaneSessionReset => "pane.session_reset",
            Self::PaneTurnEnded => "pane.turn_ended",
            Self::PaneQueued => "pane.queued",
            Self::PanePermissionRequested => "pane.permission_requested",
            Self::PanePermissionAnswered => "pane.permission_answered",
            Self::PaneElicitationRequested => "pane.elicitation_requested",
            Self::PaneElicitationAnswered => "pane.elicitation_answered",
            Self::PaneConfigChanging => "pane.config_changing",
            Self::PaneConfigChanged => "pane.config_changed",
            Self::PaneHarnessSwitchStarted => "pane.harness_switch_started",
            Self::PaneHarnessSwitchDone => "pane.harness_switch_done",
            Self::PaneHarnessSwitchFailed => "pane.harness_switch_failed",
            Self::PaneConfigFailed => "pane.config_failed",
            Self::PaneSessionLost => "pane.session_lost",
            Self::PaneNeedsLogin => "pane.needs_login",
            Self::PaneAuthFinished => "pane.auth_finished",
            Self::PaneUpdate => "pane.update",
            Self::PaneMessage => "pane.message",
            Self::PaneViewChanged => "pane.view.changed",
            Self::PaneCommandsChanged => "pane.commands_changed",
            Self::SkillsChanged => "skills.changed",
            Self::AttentionChanged => "attention.changed",
            Self::PaneQueuePaused => "pane.queue.paused",
            Self::PaneQueueResumed => "pane.queue.resumed",
            Self::TaskCreated => "task.created",
            Self::TaskMoved => "task.moved",
            Self::TaskClaimed => "task.claimed",
            Self::TaskReleased => "task.released",
            Self::TaskCommented => "task.commented",
            Self::TaskSubitemChanged => "task.subitem_changed",
            Self::TaskBlocked => "task.blocked",
            Self::TaskUnblocked => "task.unblocked",
            Self::TaskPhraseChanged => "task.phrase_changed",
            Self::TaskUpdated => "task.updated",
            Self::TaskAttention => "task.attention",
            Self::LoopTick => "loop.tick",
            Self::LoopStopped => "loop.stopped",
            Self::UsageChanged => "usage.changed",
            Self::FileChangedOnDisk => "file.changed_on_disk",
            Self::FileSaved => "file.saved",
            Self::FileConflict => "file.conflict",
            Self::FileSaveFailed => "file.save_failed",
            Self::LspDiagnostics => "lsp.diagnostics",
            Self::EditorAgentCursor => "editor.agent_cursor",
            Self::EditorReviewRequested => "editor.review_requested",
            Self::ProjectTreeChanged => "project.tree_changed",
            Self::ProjectEntryRenamed => "project.entry_renamed",
            Self::EditorTabsUpdated => "editor.tabs_updated",
            Self::ServersLocalChanged => "servers.local.changed",
            Self::WebNavigated => "web.navigated",
            Self::WebConsoleCounts => "web.console_counts",
            Self::WebAgentDriving => "web.agent_driving",
            Self::WritingChanged => "writing.changed",
            Self::AvatarChanged => "avatar.changed",
            Self::AvatarBuildProgress => "avatar.build.progress",
            Self::AvatarModelsChanged => "avatar.models.changed",
            Self::AvatarModelsProgress => "avatar.models.progress",
            Self::MoveUpdated => "move.updated",
            Self::MoveProgress => "move.progress",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventDescriptor {
    pub name: EventName,
    pub params_type: &'static str,
    pub durable: bool,
}
pub const EVENTS: &[EventDescriptor] = &[
    EventDescriptor {
        name: EventName::AuthChallenge,
        params_type: "AuthChallengeEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::StateSnapshotPart,
        params_type: "StateSnapshotPartEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::WorkspaceCreated,
        params_type: "WorkspaceCreatedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::WorkspaceRenamed,
        params_type: "WorkspaceRenamedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::WorkspaceLayoutUpdated,
        params_type: "WorkspaceLayoutUpdatedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::WorkspaceClosed,
        params_type: "WorkspaceClosedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneCreated,
        params_type: "PaneCreatedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneRenamed,
        params_type: "PaneRenamedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneClosed,
        params_type: "PaneClosedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneStateChanged,
        params_type: "PaneStateChangedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::StreamReplayStart,
        params_type: "StreamReplayStartEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::StreamReplayDone,
        params_type: "StreamReplayDoneEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::StreamResized,
        params_type: "StreamResizedEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::StreamGap,
        params_type: "StreamGapEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::DevicePairRequested,
        params_type: "DevicePairRequestedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::DevicePaired,
        params_type: "DevicePairedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::DeviceRevoked,
        params_type: "DeviceRevokedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::DevicePairTailnetChanged,
        params_type: "DevicePairTailnetChangedEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::PairResult,
        params_type: "PairResultEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::EngineUpdating,
        params_type: "EngineUpdatingEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::EngineRestarted,
        params_type: "EngineRestartedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::EngineReachabilityChanged,
        params_type: "EngineReachability",
        durable: false,
    },
    EventDescriptor {
        name: EventName::PtydReconnected,
        params_type: "PtydReconnectedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PtydLost,
        params_type: "PtydLostEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneUpdated,
        params_type: "PaneUpdatedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::SettingsChanged,
        params_type: "SettingsChangedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PowerChanged,
        params_type: "PowerStatus",
        durable: false,
    },
    EventDescriptor {
        name: EventName::ProjectTrustChanged,
        params_type: "ProjectTrustChangedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneSessionStarted,
        params_type: "PaneSessionStartedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneSessionReset,
        params_type: "PaneSessionResetEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneTurnEnded,
        params_type: "PaneTurnEndedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneQueued,
        params_type: "PaneQueuedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PanePermissionRequested,
        params_type: "PanePermissionRequestedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PanePermissionAnswered,
        params_type: "PanePermissionAnsweredEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneElicitationRequested,
        params_type: "PaneElicitationRequestedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneElicitationAnswered,
        params_type: "PaneElicitationAnsweredEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneConfigChanging,
        params_type: "PaneConfigChangingEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneConfigChanged,
        params_type: "PaneConfigChangedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneHarnessSwitchStarted,
        params_type: "PaneHarnessSwitchStartedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneHarnessSwitchDone,
        params_type: "PaneHarnessSwitchDoneEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneHarnessSwitchFailed,
        params_type: "PaneHarnessSwitchFailedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneConfigFailed,
        params_type: "PaneConfigFailedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneSessionLost,
        params_type: "PaneSessionLostEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneNeedsLogin,
        params_type: "PaneNeedsLoginEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneAuthFinished,
        params_type: "PaneAuthFinishedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneUpdate,
        params_type: "PaneUpdateEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneMessage,
        params_type: "PaneMessageEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::PaneViewChanged,
        params_type: "PaneViewChangedEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::PaneCommandsChanged,
        params_type: "PaneCommandsChangedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::SkillsChanged,
        params_type: "SkillsChangedEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::AttentionChanged,
        params_type: "AttentionChangedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneQueuePaused,
        params_type: "PaneQueueStateEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::PaneQueueResumed,
        params_type: "PaneQueueStateEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::TaskCreated,
        params_type: "TaskCreatedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::TaskMoved,
        params_type: "TaskMovedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::TaskClaimed,
        params_type: "TaskClaimedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::TaskReleased,
        params_type: "TaskReleasedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::TaskCommented,
        params_type: "TaskCommentedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::TaskSubitemChanged,
        params_type: "TaskSubitemChangedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::TaskBlocked,
        params_type: "TaskBlockedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::TaskUnblocked,
        params_type: "TaskUnblockedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::TaskPhraseChanged,
        params_type: "TaskPhraseChangedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::TaskUpdated,
        params_type: "TaskUpdatedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::TaskAttention,
        params_type: "TaskAttentionEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::LoopTick,
        params_type: "LoopTickEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::LoopStopped,
        params_type: "LoopStoppedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::UsageChanged,
        params_type: "UsageChangedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::FileChangedOnDisk,
        params_type: "FileChangedOnDiskEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::FileSaved,
        params_type: "FileSavedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::FileConflict,
        params_type: "FileConflictEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::FileSaveFailed,
        params_type: "FileSaveFailedEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::LspDiagnostics,
        params_type: "LspDiagnosticsEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::EditorAgentCursor,
        params_type: "EditorAgentCursorEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::EditorReviewRequested,
        params_type: "EditorReviewRequestedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::ProjectTreeChanged,
        params_type: "ProjectTreeChangedEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::ProjectEntryRenamed,
        params_type: "ProjectEntryRenamedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::EditorTabsUpdated,
        params_type: "EditorTabsUpdatedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::ServersLocalChanged,
        params_type: "ServersLocalChangedEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::WebNavigated,
        params_type: "WebNavigatedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::WebConsoleCounts,
        params_type: "WebConsoleCountsEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::WebAgentDriving,
        params_type: "WebAgentDrivingEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::WritingChanged,
        params_type: "WritingChangedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::AvatarChanged,
        params_type: "AvatarChangedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::AvatarBuildProgress,
        params_type: "AvatarBuildProgressEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::AvatarModelsChanged,
        params_type: "AvatarModelsStatus",
        durable: false,
    },
    EventDescriptor {
        name: EventName::AvatarModelsProgress,
        params_type: "AvatarModelsProgressEvent",
        durable: false,
    },
    EventDescriptor {
        name: EventName::MoveUpdated,
        params_type: "MoveUpdatedEvent",
        durable: true,
    },
    EventDescriptor {
        name: EventName::MoveProgress,
        params_type: "MoveProgressEvent",
        durable: false,
    },
];
// Events with no `EventParams` type:
// pane.update: has union params (PaneUpdateEvent), so the engine builds it as JSON.
// pane.queue.paused, pane.queue.resumed: share one params type (PaneQueueStateEvent), so the engine builds it as JSON.
/// The parameters of one event as the engine builds them.
pub trait EventParams: serde::Serialize {
    const NAME: EventName;
    /// The event name and its JSON parameters, ready for the store or the wire.
    fn to_event(&self) -> Result<(String, serde_json::Value), serde_json::Error> {
        Ok((Self::NAME.as_str().to_owned(), serde_json::to_value(self)?))
    }
}
impl EventParams for AuthChallengeEvent {
    const NAME: EventName = EventName::AuthChallenge;
}
impl EventParams for StateSnapshotPartEvent {
    const NAME: EventName = EventName::StateSnapshotPart;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct WorkspaceCreatedDraft {
    #[serde(rename = "workspace")]
    pub workspace: Workspace,
}
impl EventParams for WorkspaceCreatedDraft {
    const NAME: EventName = EventName::WorkspaceCreated;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct WorkspaceRenamedDraft {
    #[serde(rename = "workspace")]
    pub workspace: Workspace,
}
impl EventParams for WorkspaceRenamedDraft {
    const NAME: EventName = EventName::WorkspaceRenamed;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct WorkspaceLayoutUpdatedDraft {
    #[serde(rename = "workspace")]
    pub workspace: Workspace,
}
impl EventParams for WorkspaceLayoutUpdatedDraft {
    const NAME: EventName = EventName::WorkspaceLayoutUpdated;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct WorkspaceClosedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
}
impl EventParams for WorkspaceClosedDraft {
    const NAME: EventName = EventName::WorkspaceClosed;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneCreatedDraft {
    #[serde(rename = "pane")]
    pub pane: Pane,
    #[serde(rename = "file", skip_serializing_if = "Option::is_none")]
    pub file: Option<FileDocument>,
    #[serde(rename = "writingDocument", skip_serializing_if = "Option::is_none")]
    pub writing_document: Option<WritingDocument>,
}
impl EventParams for PaneCreatedDraft {
    const NAME: EventName = EventName::PaneCreated;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneRenamedDraft {
    #[serde(rename = "pane")]
    pub pane: Pane,
}
impl EventParams for PaneRenamedDraft {
    const NAME: EventName = EventName::PaneRenamed;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneClosedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
}
impl EventParams for PaneClosedDraft {
    const NAME: EventName = EventName::PaneClosed;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneStateChangedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "state")]
    pub state: PaneState,
    #[serde(rename = "confidence")]
    pub confidence: f64,
    #[serde(rename = "phrase")]
    pub phrase: String,
    #[serde(rename = "source")]
    pub source: StateSource,
}
impl EventParams for PaneStateChangedDraft {
    const NAME: EventName = EventName::PaneStateChanged;
}
impl EventParams for StreamReplayStartEvent {
    const NAME: EventName = EventName::StreamReplayStart;
}
impl EventParams for StreamReplayDoneEvent {
    const NAME: EventName = EventName::StreamReplayDone;
}
impl EventParams for StreamResizedEvent {
    const NAME: EventName = EventName::StreamResized;
}
impl EventParams for StreamGapEvent {
    const NAME: EventName = EventName::StreamGap;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DevicePairRequestedDraft {
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "deviceName")]
    pub device_name: String,
    #[serde(rename = "fingerprint")]
    pub fingerprint: String,
    #[serde(rename = "deviceKind", skip_serializing_if = "Option::is_none")]
    pub device_kind: Option<DeviceKind>,
}
impl EventParams for DevicePairRequestedDraft {
    const NAME: EventName = EventName::DevicePairRequested;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DevicePairedDraft {
    #[serde(rename = "device")]
    pub device: Device,
}
impl EventParams for DevicePairedDraft {
    const NAME: EventName = EventName::DevicePaired;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DeviceRevokedDraft {
    #[serde(rename = "deviceId")]
    pub device_id: Id,
}
impl EventParams for DeviceRevokedDraft {
    const NAME: EventName = EventName::DeviceRevoked;
}
impl EventParams for DevicePairTailnetChangedEvent {
    const NAME: EventName = EventName::DevicePairTailnetChanged;
}
impl EventParams for PairResultEvent {
    const NAME: EventName = EventName::PairResult;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct EngineUpdatingDraft {
    #[serde(rename = "generation")]
    pub generation: u32,
}
impl EventParams for EngineUpdatingDraft {
    const NAME: EventName = EventName::EngineUpdating;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct EngineRestartedDraft {
    #[serde(rename = "generation")]
    pub generation: u32,
}
impl EventParams for EngineRestartedDraft {
    const NAME: EventName = EventName::EngineRestarted;
}
impl EventParams for EngineReachability {
    const NAME: EventName = EventName::EngineReachabilityChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PtydReconnectedDraft {
    #[serde(rename = "generation")]
    pub generation: u32,
}
impl EventParams for PtydReconnectedDraft {
    const NAME: EventName = EventName::PtydReconnected;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PtydLostDraft {
    #[serde(rename = "reason")]
    pub reason: String,
}
impl EventParams for PtydLostDraft {
    const NAME: EventName = EventName::PtydLost;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneUpdatedDraft {
    #[serde(rename = "pane")]
    pub pane: Pane,
}
impl EventParams for PaneUpdatedDraft {
    const NAME: EventName = EventName::PaneUpdated;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SettingsChangedDraft {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "value")]
    pub value: JsonValue,
}
impl EventParams for SettingsChangedDraft {
    const NAME: EventName = EventName::SettingsChanged;
}
impl EventParams for PowerStatus {
    const NAME: EventName = EventName::PowerChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ProjectTrustChangedDraft {
    #[serde(rename = "workspaceIds")]
    pub workspace_ids: Vec<Id>,
    #[serde(rename = "trust")]
    pub trust: ProjectTrust,
}
impl EventParams for ProjectTrustChangedDraft {
    const NAME: EventName = EventName::ProjectTrustChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneSessionStartedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "sessionId")]
    pub session_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "options")]
    pub options: Vec<ConfigOption>,
}
impl EventParams for PaneSessionStartedDraft {
    const NAME: EventName = EventName::PaneSessionStarted;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneSessionResetDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
}
impl EventParams for PaneSessionResetDraft {
    const NAME: EventName = EventName::PaneSessionReset;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneTurnEndedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "stopReason")]
    pub stop_reason: TurnStopReason,
}
impl EventParams for PaneTurnEndedDraft {
    const NAME: EventName = EventName::PaneTurnEnded;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneQueuedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "n")]
    pub n: u32,
    #[serde(rename = "promptIds")]
    pub prompt_ids: Vec<Id>,
    #[serde(rename = "draft")]
    pub draft: bool,
    #[serde(rename = "agentMessage", skip_serializing_if = "Option::is_none")]
    pub agent_message: Option<AgentMessageSource>,
    #[serde(rename = "paneName", skip_serializing_if = "Option::is_none")]
    pub pane_name: Option<String>,
}
impl EventParams for PaneQueuedDraft {
    const NAME: EventName = EventName::PaneQueued;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PanePermissionRequestedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "detail")]
    pub detail: String,
    #[serde(rename = "presentation", skip_serializing_if = "Option::is_none")]
    pub presentation: Option<PermissionPresentation>,
    #[serde(rename = "options")]
    pub options: Vec<PermissionOption>,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub kind: Option<PermissionRequestKind>,
    #[serde(rename = "domain", skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
}
impl EventParams for PanePermissionRequestedDraft {
    const NAME: EventName = EventName::PanePermissionRequested;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PanePermissionAnsweredDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "result")]
    pub result: PermissionResult,
    #[serde(rename = "optionId", skip_serializing_if = "Option::is_none")]
    pub option_id: Option<Id>,
    #[serde(rename = "by")]
    pub by: DecisionBy,
}
impl EventParams for PanePermissionAnsweredDraft {
    const NAME: EventName = EventName::PanePermissionAnswered;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneElicitationRequestedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "generation")]
    pub generation: u32,
    #[serde(rename = "promptId")]
    pub prompt_id: Id,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "schema")]
    pub schema: JsonValue,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
}
impl EventParams for PaneElicitationRequestedDraft {
    const NAME: EventName = EventName::PaneElicitationRequested;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneElicitationAnsweredDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "requestId")]
    pub request_id: Id,
    #[serde(rename = "result")]
    pub result: ElicitationResult,
    #[serde(rename = "by")]
    pub by: DecisionBy,
}
impl EventParams for PaneElicitationAnsweredDraft {
    const NAME: EventName = EventName::PaneElicitationAnswered;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneConfigChangingDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "configId")]
    pub config_id: Id,
    #[serde(rename = "value")]
    pub value: ConfigValue,
    #[serde(rename = "operationId")]
    pub operation_id: Id,
}
impl EventParams for PaneConfigChangingDraft {
    const NAME: EventName = EventName::PaneConfigChanging;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneConfigChangedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "configId")]
    pub config_id: Id,
    #[serde(rename = "value")]
    pub value: ConfigValue,
    #[serde(rename = "options")]
    pub options: Vec<ConfigOption>,
    #[serde(rename = "sessionPreserved")]
    pub session_preserved: bool,
}
impl EventParams for PaneConfigChangedDraft {
    const NAME: EventName = EventName::PaneConfigChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneHarnessSwitchStartedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "fromHarness")]
    pub from_harness: Id,
    #[serde(rename = "toHarness")]
    pub to_harness: Id,
}
impl EventParams for PaneHarnessSwitchStartedDraft {
    const NAME: EventName = EventName::PaneHarnessSwitchStarted;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneHarnessSwitchDoneDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "fromHarness")]
    pub from_harness: Id,
    #[serde(rename = "toHarness")]
    pub to_harness: Id,
    #[serde(rename = "newSessionId")]
    pub new_session_id: Id,
    #[serde(rename = "markerSeq")]
    pub marker_seq: Decimal,
}
impl EventParams for PaneHarnessSwitchDoneDraft {
    const NAME: EventName = EventName::PaneHarnessSwitchDone;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneHarnessSwitchFailedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "fromHarness")]
    pub from_harness: Id,
    #[serde(rename = "toHarness")]
    pub to_harness: Id,
    #[serde(rename = "reason")]
    pub reason: String,
    #[serde(rename = "restored")]
    pub restored: bool,
}
impl EventParams for PaneHarnessSwitchFailedDraft {
    const NAME: EventName = EventName::PaneHarnessSwitchFailed;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneConfigFailedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "configId")]
    pub config_id: Id,
    #[serde(rename = "value")]
    pub value: ConfigValue,
    #[serde(rename = "reason")]
    pub reason: String,
}
impl EventParams for PaneConfigFailedDraft {
    const NAME: EventName = EventName::PaneConfigFailed;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneSessionLostDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "reason")]
    pub reason: String,
    #[serde(rename = "recovery")]
    pub recovery: SessionRecovery,
}
impl EventParams for PaneSessionLostDraft {
    const NAME: EventName = EventName::PaneSessionLost;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneNeedsLoginDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "harness")]
    pub harness: Id,
    #[serde(rename = "authMethods")]
    pub auth_methods: Vec<AuthMethod>,
}
impl EventParams for PaneNeedsLoginDraft {
    const NAME: EventName = EventName::PaneNeedsLogin;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneAuthFinishedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "ok")]
    pub ok: bool,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
impl EventParams for PaneAuthFinishedDraft {
    const NAME: EventName = EventName::PaneAuthFinished;
}
impl EventParams for PaneMessageEvent {
    const NAME: EventName = EventName::PaneMessage;
}
impl EventParams for PaneViewChangedEvent {
    const NAME: EventName = EventName::PaneViewChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PaneCommandsChangedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
}
impl EventParams for PaneCommandsChangedDraft {
    const NAME: EventName = EventName::PaneCommandsChanged;
}
impl EventParams for SkillsChangedEvent {
    const NAME: EventName = EventName::SkillsChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct AttentionChangedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "count")]
    pub count: u32,
    #[serde(rename = "items")]
    pub items: Vec<AttentionItem>,
}
impl EventParams for AttentionChangedDraft {
    const NAME: EventName = EventName::AttentionChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TaskCreatedDraft {
    #[serde(rename = "task")]
    pub task: Task,
}
impl EventParams for TaskCreatedDraft {
    const NAME: EventName = EventName::TaskCreated;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TaskMovedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "actor")]
    pub actor: String,
    #[serde(rename = "from")]
    pub from: TaskState,
    #[serde(rename = "to")]
    pub to: TaskState,
    #[serde(rename = "reason")]
    pub reason: String,
}
impl EventParams for TaskMovedDraft {
    const NAME: EventName = EventName::TaskMoved;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TaskClaimedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "attempt")]
    pub attempt: u32,
}
impl EventParams for TaskClaimedDraft {
    const NAME: EventName = EventName::TaskClaimed;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TaskReleasedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "reason")]
    pub reason: String,
    #[serde(rename = "attempt")]
    pub attempt: u32,
}
impl EventParams for TaskReleasedDraft {
    const NAME: EventName = EventName::TaskReleased;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TaskCommentedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "comment")]
    pub comment: Comment,
}
impl EventParams for TaskCommentedDraft {
    const NAME: EventName = EventName::TaskCommented;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TaskSubitemChangedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "subitem")]
    pub subitem: Subitem,
}
impl EventParams for TaskSubitemChangedDraft {
    const NAME: EventName = EventName::TaskSubitemChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TaskBlockedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "kind")]
    pub kind: BlockingKind,
    #[serde(rename = "reason")]
    pub reason: String,
}
impl EventParams for TaskBlockedDraft {
    const NAME: EventName = EventName::TaskBlocked;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TaskUnblockedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "reason")]
    pub reason: String,
}
impl EventParams for TaskUnblockedDraft {
    const NAME: EventName = EventName::TaskUnblocked;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TaskPhraseChangedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "phrase")]
    pub phrase: String,
}
impl EventParams for TaskPhraseChangedDraft {
    const NAME: EventName = EventName::TaskPhraseChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TaskUpdatedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "version")]
    pub version: u32,
}
impl EventParams for TaskUpdatedDraft {
    const NAME: EventName = EventName::TaskUpdated;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TaskAttentionDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "taskId")]
    pub task_id: Id,
    #[serde(rename = "n")]
    pub n: u32,
}
impl EventParams for TaskAttentionDraft {
    const NAME: EventName = EventName::TaskAttention;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LoopTickDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "round")]
    pub round: u32,
    #[serde(rename = "of")]
    pub of: u32,
}
impl EventParams for LoopTickDraft {
    const NAME: EventName = EventName::LoopTick;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LoopStoppedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "reason")]
    pub reason: String,
}
impl EventParams for LoopStoppedDraft {
    const NAME: EventName = EventName::LoopStopped;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct UsageChangedDraft {
    #[serde(rename = "provider")]
    pub provider: UsageProvider,
    #[serde(rename = "state")]
    pub state: UsageState,
    #[serde(rename = "unavailableReason", skip_serializing_if = "Option::is_none")]
    pub unavailable_reason: Option<UsageUnavailableReason>,
    #[serde(rename = "primary", skip_serializing_if = "Option::is_none")]
    pub primary: Option<UsageWindow>,
    #[serde(rename = "secondary", skip_serializing_if = "Option::is_none")]
    pub secondary: Option<UsageWindow>,
    #[serde(rename = "activity", skip_serializing_if = "Option::is_none")]
    pub activity: Option<UsageActivity>,
    #[serde(rename = "source")]
    pub source: UsageSource,
    #[serde(rename = "fetchedAt")]
    pub fetched_at: String,
}
impl EventParams for UsageChangedDraft {
    const NAME: EventName = EventName::UsageChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FileChangedOnDiskDraft {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "diskRevision")]
    pub disk_revision: Decimal,
    #[serde(rename = "changedLines")]
    pub changed_lines: Vec<u32>,
}
impl EventParams for FileChangedOnDiskDraft {
    const NAME: EventName = EventName::FileChangedOnDisk;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FileSavedDraft {
    #[serde(rename = "file")]
    pub file: FileDocument,
    #[serde(rename = "by")]
    pub by: FileAuthor,
}
impl EventParams for FileSavedDraft {
    const NAME: EventName = EventName::FileSaved;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FileConflictDraft {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "baseRevision")]
    pub base_revision: Decimal,
    #[serde(rename = "draftRevision")]
    pub draft_revision: Decimal,
    #[serde(rename = "diskRevision")]
    pub disk_revision: Decimal,
}
impl EventParams for FileConflictDraft {
    const NAME: EventName = EventName::FileConflict;
}
impl EventParams for FileSaveFailedEvent {
    const NAME: EventName = EventName::FileSaveFailed;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LspDiagnosticsDraft {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "items")]
    pub items: Vec<FileDiagnostic>,
}
impl EventParams for LspDiagnosticsDraft {
    const NAME: EventName = EventName::LspDiagnostics;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct EditorAgentCursorDraft {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "position")]
    pub position: TextPosition,
}
impl EventParams for EditorAgentCursorDraft {
    const NAME: EventName = EventName::EditorAgentCursor;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct EditorReviewRequestedDraft {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "hunks")]
    pub hunks: Vec<DiffHunk>,
}
impl EventParams for EditorReviewRequestedDraft {
    const NAME: EventName = EventName::EditorReviewRequested;
}
impl EventParams for ProjectTreeChangedEvent {
    const NAME: EventName = EventName::ProjectTreeChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ProjectEntryRenamedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "from")]
    pub from: String,
    #[serde(rename = "to")]
    pub to: String,
    #[serde(rename = "files")]
    pub files: Vec<FileDocument>,
}
impl EventParams for ProjectEntryRenamedDraft {
    const NAME: EventName = EventName::ProjectEntryRenamed;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct EditorTabsUpdatedDraft {
    #[serde(rename = "workspaceId")]
    pub workspace_id: Id,
    #[serde(rename = "tabs")]
    pub tabs: Vec<EditorTab>,
}
impl EventParams for EditorTabsUpdatedDraft {
    const NAME: EventName = EventName::EditorTabsUpdated;
}
impl EventParams for ServersLocalChangedEvent {
    const NAME: EventName = EventName::ServersLocalChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct WebNavigatedDraft {
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "navigationGeneration")]
    pub navigation_generation: Decimal,
    #[serde(rename = "url")]
    pub url: String,
    #[serde(rename = "title")]
    pub title: String,
}
impl EventParams for WebNavigatedDraft {
    const NAME: EventName = EventName::WebNavigated;
}
impl EventParams for WebConsoleCountsEvent {
    const NAME: EventName = EventName::WebConsoleCounts;
}
impl EventParams for WebAgentDrivingEvent {
    const NAME: EventName = EventName::WebAgentDriving;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct WritingChangedDraft {
    #[serde(rename = "fileId")]
    pub file_id: Id,
    #[serde(rename = "paneId")]
    pub pane_id: Id,
    #[serde(rename = "revision")]
    pub revision: Decimal,
    #[serde(rename = "sidecarRevision")]
    pub sidecar_revision: Decimal,
}
impl EventParams for WritingChangedDraft {
    const NAME: EventName = EventName::WritingChanged;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct AvatarChangedDraft {
    #[serde(rename = "avatarId")]
    pub avatar_id: Id,
    #[serde(rename = "avatar", skip_serializing_if = "Option::is_none")]
    pub avatar: Option<Avatar>,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "binding", skip_serializing_if = "Option::is_none")]
    pub binding: Option<AvatarBinding>,
    #[serde(rename = "removed", skip_serializing_if = "Option::is_none")]
    pub removed: Option<bool>,
}
impl EventParams for AvatarChangedDraft {
    const NAME: EventName = EventName::AvatarChanged;
}
impl EventParams for AvatarBuildProgressEvent {
    const NAME: EventName = EventName::AvatarBuildProgress;
}
impl EventParams for AvatarModelsStatus {
    const NAME: EventName = EventName::AvatarModelsChanged;
}
impl EventParams for AvatarModelsProgressEvent {
    const NAME: EventName = EventName::AvatarModelsProgress;
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct MoveUpdatedDraft {
    #[serde(rename = "moveId")]
    pub move_id: Id,
    #[serde(rename = "side")]
    pub side: MoveSide,
    #[serde(rename = "state")]
    pub state: MoveState,
    #[serde(rename = "paneId", skip_serializing_if = "Option::is_none")]
    pub pane_id: Option<Id>,
    #[serde(rename = "workspaceId", skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<Id>,
    #[serde(rename = "peer", skip_serializing_if = "Option::is_none")]
    pub peer: Option<MovePeer>,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(rename = "manifest", skip_serializing_if = "Option::is_none")]
    pub manifest: Option<MoveManifest>,
    #[serde(rename = "warnings", skip_serializing_if = "Option::is_none")]
    pub warnings: Option<Vec<MoveWarning>>,
    #[serde(rename = "continuation", skip_serializing_if = "Option::is_none")]
    pub continuation: Option<MoveContinuation>,
    #[serde(rename = "commitSeq", skip_serializing_if = "Option::is_none")]
    pub commit_seq: Option<Decimal>,
    #[serde(rename = "branch", skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}
impl EventParams for MoveUpdatedDraft {
    const NAME: EventName = EventName::MoveUpdated;
}
impl EventParams for MoveProgressEvent {
    const NAME: EventName = EventName::MoveProgress;
}
pub mod method {
    pub const HELLO: &str = "hello";
    pub const STATE_SNAPSHOT: &str = "state.snapshot";
    pub const EVENTS_SUBSCRIBE: &str = "events.subscribe";
    pub const WORKSPACE_LIST: &str = "workspace.list";
    pub const WORKSPACE_CREATE: &str = "workspace.create";
    pub const WORKSPACE_RENAME: &str = "workspace.rename";
    pub const WORKSPACE_LAYOUT_SET: &str = "workspace.layout.set";
    pub const WORKSPACE_CLOSE: &str = "workspace.close";
    pub const WORKSPACE_FOCUS: &str = "workspace.focus";
    pub const PANE_CREATE: &str = "pane.create";
    pub const PANE_ROLE_SET: &str = "pane.role.set";
    pub const PANE_CLOSE: &str = "pane.close";
    pub const PANE_FOCUS: &str = "pane.focus";
    pub const PANE_RENAME: &str = "pane.rename";
    pub const PANE_SIZE_CLAIM: &str = "pane.size.claim";
    pub const PANE_SIZE_RELEASE: &str = "pane.size.release";
    pub const PANE_RESIZE: &str = "pane.resize";
    pub const PANE_INPUT: &str = "pane.input";
    pub const PANE_STREAM_SUBSCRIBE: &str = "pane.stream.subscribe";
    pub const PANE_STREAM_UNSUBSCRIBE: &str = "pane.stream.unsubscribe";
    pub const PANE_RECORD_SET: &str = "pane.record.set";
    pub const PANE_EXPERIMENT_SET: &str = "pane.experiment.set";
    pub const PANE_EXPERIMENT_DELETE: &str = "pane.experiment.delete";
    pub const PANE_EXPERIMENT_EXPORT: &str = "pane.experiment.export";
    pub const DEVICE_PAIR_START: &str = "device.pair.start";
    pub const DEVICE_PAIR_DECIDE: &str = "device.pair.decide";
    pub const DEVICE_LIST: &str = "device.list";
    pub const DEVICE_REVOKE: &str = "device.revoke";
    pub const DEVICE_NOTICE_LIST: &str = "device.notice.list";
    pub const DEVICE_NOTICE_DISMISS: &str = "device.notice.dismiss";
    pub const DEVICE_PANES_LIST: &str = "device.panes.list";
    pub const PUSH_REGISTER: &str = "push.register";
    pub const PUSH_UNREGISTER: &str = "push.unregister";
    pub const PAIR_BEGIN: &str = "pair.begin";
    pub const PAIR_PROVE: &str = "pair.prove";
    pub const ENGINE_STATUS: &str = "engine.status";
    pub const ENGINE_READINESS: &str = "engine.readiness";
    pub const SETTINGS_GET: &str = "settings.get";
    pub const SETTINGS_SET: &str = "settings.set";
    pub const POWER_STATUS: &str = "power.status";
    pub const PANE_PROMPT: &str = "pane.prompt";
    pub const PANE_VIEW_READ: &str = "pane.view.read";
    pub const PANE_VIEW_BIND: &str = "pane.view.bind";
    pub const PANE_VIEW_ASK: &str = "pane.view.ask";
    pub const PANE_VIEW_ANSWER: &str = "pane.view.answer";
    pub const AGENT_MESSAGE_STATUS: &str = "agent.message.status";
    pub const PANE_MESSAGE_PASTE: &str = "pane.message.paste";
    pub const PANE_MESSAGE_DISMISS: &str = "pane.message.dismiss";
    pub const PANE_VIEW_SAY: &str = "pane.view.say";
    pub const AGENT_LIST: &str = "agent.list";
    pub const AGENT_MESSAGE: &str = "agent.message";
    pub const AGENT_REPORT_PROBLEM: &str = "agent.report_problem";
    pub const AGENT_PANE_OPEN: &str = "agent.pane.open";
    pub const PANE_QUEUE_LIST: &str = "pane.queue.list";
    pub const PANE_QUEUE_REMOVE: &str = "pane.queue.remove";
    pub const PANE_CANCEL: &str = "pane.cancel";
    pub const PANE_PERMISSION_ANSWER: &str = "pane.permission.answer";
    pub const PANE_ELICITATION_ANSWER: &str = "pane.elicitation.answer";
    pub const PANE_CONFIG_SET: &str = "pane.config.set";
    pub const PANE_HARNESS_SWITCH: &str = "pane.harness.switch";
    pub const PANE_SESSION_RESET: &str = "pane.session.reset";
    pub const PANE_AUTH_START: &str = "pane.auth.start";
    pub const PANE_AUTH_CANCEL: &str = "pane.auth.cancel";
    pub const PANE_AUTH_LOGOUT: &str = "pane.auth.logout";
    pub const PANE_TRANSCRIPT: &str = "pane.transcript";
    pub const PANE_DRAFT: &str = "pane.draft";
    pub const HARNESS_LIST: &str = "harness.list";
    pub const HARNESS_CUSTOM_LIST: &str = "harness.custom.list";
    pub const HARNESS_CUSTOM_CREATE: &str = "harness.custom.create";
    pub const HARNESS_CUSTOM_UPDATE: &str = "harness.custom.update";
    pub const HARNESS_CUSTOM_REMOVE: &str = "harness.custom.remove";
    pub const PANE_COMMANDS_LIST: &str = "pane.commands.list";
    pub const SKILLS_LIST: &str = "skills.list";
    pub const SKILLS_READ: &str = "skills.read";
    pub const SKILLS_CREATE: &str = "skills.create";
    pub const SKILLS_UPDATE: &str = "skills.update";
    pub const SKILLS_DELETE: &str = "skills.delete";
    pub const MODEL_LIST: &str = "model.list";
    pub const PANE_QUEUE_RESUME: &str = "pane.queue.resume";
    pub const TASK_CREATE: &str = "task.create";
    pub const TASK_NEXT: &str = "task.next";
    pub const TASK_SHOW: &str = "task.show";
    pub const TASK_LIST: &str = "task.list";
    pub const TASK_COMMENTS: &str = "task.comments";
    pub const TASK_UPDATE: &str = "task.update";
    pub const TASK_COMMENT: &str = "task.comment";
    pub const TASK_SUBITEM_ADD: &str = "task.subitem.add";
    pub const TASK_SUBITEM_DONE: &str = "task.subitem.done";
    pub const TASK_BLOCK: &str = "task.block";
    pub const TASK_RELEASE: &str = "task.release";
    pub const TASK_REQUEST_REVIEW: &str = "task.request_review";
    pub const TASK_COMPLETE: &str = "task.complete";
    pub const TASK_DISPATCH: &str = "task.dispatch";
    pub const TASK_UNBLOCK: &str = "task.unblock";
    pub const TASK_MOVE: &str = "task.move";
    pub const TASK_WORKTREE_CLEAN: &str = "task.worktree.clean";
    pub const LOOP_SET: &str = "loop.set";
    pub const USAGE_LIST: &str = "usage.list";
    pub const USAGE_REFRESH: &str = "usage.refresh";
    pub const FILE_OPEN: &str = "file.open";
    pub const FILE_READ: &str = "file.read";
    pub const FILE_WRITE: &str = "file.write";
    pub const FILE_SAVE: &str = "file.save";
    pub const FILE_WATCH: &str = "file.watch";
    pub const FILE_HISTORY: &str = "file.history";
    pub const FILE_REVERT: &str = "file.revert";
    pub const FILE_UNDO: &str = "file.undo";
    pub const FILE_REDO: &str = "file.redo";
    pub const FILE_SEARCH: &str = "file.search";
    pub const FILE_FIND: &str = "file.find";
    pub const FILE_REPLACE: &str = "file.replace";
    pub const FILE_SYMBOLS: &str = "file.symbols";
    pub const FILE_DEFINITION: &str = "file.definition";
    pub const FILE_REFERENCES: &str = "file.references";
    pub const FILE_DIAGNOSTICS: &str = "file.diagnostics";
    pub const FILE_DIFF: &str = "file.diff";
    pub const FILE_FORMAT: &str = "file.format";
    pub const PROJECT_TREE_LIST: &str = "project.tree.list";
    pub const PROJECT_TREE_WATCH: &str = "project.tree.watch";
    pub const FOLDER_LIST: &str = "folder.list";
    pub const PROJECT_FOLDER_CREATE: &str = "project.folder.create";
    pub const PROJECT_ENTRY_CREATE: &str = "project.entry.create";
    pub const PROJECT_ENTRY_RENAME: &str = "project.entry.rename";
    pub const PROJECT_ENTRY_DELETE: &str = "project.entry.delete";
    pub const EDITOR_TABS_LIST: &str = "editor.tabs.list";
    pub const EDITOR_TABS_MOVE: &str = "editor.tabs.move";
    pub const EDITOR_REVIEW_ACCEPT: &str = "editor.review.accept";
    pub const EDITOR_REVIEW_REJECT: &str = "editor.review.reject";
    pub const EDITOR_REVIEW_COMMENT: &str = "editor.review.comment";
    pub const PROJECT_TRUST_SET: &str = "project.trust.set";
    pub const LSP_STATUS: &str = "lsp.status";
    pub const SERVERS_LOCAL_LIST: &str = "servers.local.list";
    pub const WEB_OPEN: &str = "web.open";
    pub const WEB_NAVIGATE: &str = "web.navigate";
    pub const WEB_SNAPSHOT: &str = "web.snapshot";
    pub const WEB_CLICK: &str = "web.click";
    pub const WEB_TYPE: &str = "web.type";
    pub const WEB_PRESS: &str = "web.press";
    pub const WEB_HOVER: &str = "web.hover";
    pub const WEB_SELECT: &str = "web.select";
    pub const WEB_SCROLL: &str = "web.scroll";
    pub const WEB_WAIT: &str = "web.wait";
    pub const WEB_EVALUATE: &str = "web.evaluate";
    pub const WEB_SCREENSHOT: &str = "web.screenshot";
    pub const WEB_READ: &str = "web.read";
    pub const WEB_CONSOLE: &str = "web.console";
    pub const WEB_NETWORK: &str = "web.network";
    pub const WEB_RESIZE: &str = "web.resize";
    pub const WEB_CLOSE: &str = "web.close";
    pub const WEB_COMMAND: &str = "web.command";
    pub const WEB_HOST_NAVIGATED: &str = "web.host.navigated";
    pub const WEB_HOST_CONSOLE_COUNTS: &str = "web.host.console_counts";
    pub const WRITING_SECTION_LIST: &str = "writing.section.list";
    pub const WRITING_DOCUMENT_CREATE: &str = "writing.document.create";
    pub const WRITING_DOCUMENT_OPEN: &str = "writing.document.open";
    pub const WRITING_STRUCTURE: &str = "writing.structure";
    pub const WRITING_FORMAT: &str = "writing.format";
    pub const WRITING_ASSET_READ: &str = "writing.asset.read";
    pub const WRITING_PREFERENCES_SET: &str = "writing.preferences.set";
    pub const WRITING_VARIANT_REQUEST: &str = "writing.variant.request";
    pub const WRITING_VARIANT_ADD: &str = "writing.variant.add";
    pub const WRITING_VARIANT_SELECT: &str = "writing.variant.select";
    pub const WRITING_VARIANT_REMOVE: &str = "writing.variant.remove";
    pub const WRITING_BEAT_LIST: &str = "writing.beat.list";
    pub const WRITING_BEAT_PUT: &str = "writing.beat.put";
    pub const WRITING_BEAT_DELETE: &str = "writing.beat.delete";
    pub const PANE_EXPERIMENT_HOOK: &str = "pane.experiment.hook";
    pub const INK_RECOGNIZE: &str = "ink.recognize";
    pub const AVATAR_LIST: &str = "avatar.list";
    pub const AVATAR_CREATE: &str = "avatar.create";
    pub const AVATAR_RENAME: &str = "avatar.rename";
    pub const AVATAR_DELETE: &str = "avatar.delete";
    pub const AVATAR_ASSIGN: &str = "avatar.assign";
    pub const AVATAR_BUILD: &str = "avatar.build";
    pub const AVATAR_PROVIDERS: &str = "avatar.providers";
    pub const AVATAR_PROVIDER_KEY_SET: &str = "avatar.provider.key.set";
    pub const AVATAR_PROVIDER_KEY_CLEAR: &str = "avatar.provider.key.clear";
    pub const AVATAR_PACKAGE_READ: &str = "avatar.package.read";
    pub const AVATAR_MODELS_STATUS: &str = "avatar.models.status";
    pub const AVATAR_MODELS_INSTALL: &str = "avatar.models.install";
    pub const MOVE_CHECK: &str = "move.check";
    pub const MOVE_TARGET_CHECK: &str = "move.target.check";
    pub const MOVE_PREPARE: &str = "move.prepare";
    pub const MOVE_PART_GET: &str = "move.part.get";
    pub const MOVE_RECEIVE: &str = "move.receive";
    pub const MOVE_PART_PUT: &str = "move.part.put";
    pub const MOVE_MATERIALIZE: &str = "move.materialize";
    pub const MOVE_COMMIT: &str = "move.commit";
    pub const MOVE_START: &str = "move.start";
    pub const MOVE_CANCEL: &str = "move.cancel";
    pub const MOVE_PUSH: &str = "move.push";
    pub const MOVE_WORKTREE_CLEAN: &str = "move.worktree.clean";
    pub const MOVE_STATUS: &str = "move.status";
    pub const AVATAR_FRAMES_GENERATE: &str = "avatar.frames.generate";
}
pub mod method_family {
    pub const PAIR: &[&str] = &[super::method::PAIR_BEGIN, super::method::PAIR_PROVE];
    pub const TASK: &[&str] = &[
        super::method::TASK_CREATE,
        super::method::TASK_NEXT,
        super::method::TASK_SHOW,
        super::method::TASK_LIST,
        super::method::TASK_COMMENTS,
        super::method::TASK_UPDATE,
        super::method::TASK_COMMENT,
        super::method::TASK_SUBITEM_ADD,
        super::method::TASK_SUBITEM_DONE,
        super::method::TASK_BLOCK,
        super::method::TASK_RELEASE,
        super::method::TASK_REQUEST_REVIEW,
        super::method::TASK_COMPLETE,
        super::method::TASK_DISPATCH,
        super::method::TASK_UNBLOCK,
        super::method::TASK_MOVE,
        super::method::TASK_WORKTREE_CLEAN,
    ];
    pub const WEB: &[&str] = &[
        super::method::WEB_OPEN,
        super::method::WEB_NAVIGATE,
        super::method::WEB_SNAPSHOT,
        super::method::WEB_CLICK,
        super::method::WEB_TYPE,
        super::method::WEB_PRESS,
        super::method::WEB_HOVER,
        super::method::WEB_SELECT,
        super::method::WEB_SCROLL,
        super::method::WEB_WAIT,
        super::method::WEB_EVALUATE,
        super::method::WEB_SCREENSHOT,
        super::method::WEB_READ,
        super::method::WEB_CONSOLE,
        super::method::WEB_NETWORK,
        super::method::WEB_RESIZE,
        super::method::WEB_CLOSE,
        super::method::WEB_COMMAND,
        super::method::WEB_HOST_NAVIGATED,
        super::method::WEB_HOST_CONSOLE_COUNTS,
    ];
    pub const HARNESS_CUSTOM: &[&str] = &[
        super::method::HARNESS_CUSTOM_LIST,
        super::method::HARNESS_CUSTOM_CREATE,
        super::method::HARNESS_CUSTOM_UPDATE,
        super::method::HARNESS_CUSTOM_REMOVE,
    ];
    pub const ATTACHMENTS: &[&str] = &[
        super::method::PANE_PROMPT,
        super::method::WRITING_FORMAT,
        super::method::AVATAR_CREATE,
        super::method::MOVE_PART_PUT,
    ];
}
pub mod event {
    pub const AUTH_CHALLENGE: &str = "auth.challenge";
    pub const STATE_SNAPSHOT_PART: &str = "state.snapshot_part";
    pub const WORKSPACE_CREATED: &str = "workspace.created";
    pub const WORKSPACE_RENAMED: &str = "workspace.renamed";
    pub const WORKSPACE_LAYOUT_UPDATED: &str = "workspace.layout_updated";
    pub const WORKSPACE_CLOSED: &str = "workspace.closed";
    pub const PANE_CREATED: &str = "pane.created";
    pub const PANE_RENAMED: &str = "pane.renamed";
    pub const PANE_CLOSED: &str = "pane.closed";
    pub const PANE_STATE_CHANGED: &str = "pane.state_changed";
    pub const STREAM_REPLAY_START: &str = "stream.replay_start";
    pub const STREAM_REPLAY_DONE: &str = "stream.replay_done";
    pub const STREAM_RESIZED: &str = "stream.resized";
    pub const STREAM_GAP: &str = "stream.gap";
    pub const DEVICE_PAIR_REQUESTED: &str = "device.pair_requested";
    pub const DEVICE_PAIRED: &str = "device.paired";
    pub const DEVICE_REVOKED: &str = "device.revoked";
    pub const DEVICE_PAIR_TAILNET_CHANGED: &str = "device.pair_tailnet_changed";
    pub const PAIR_RESULT: &str = "pair.result";
    pub const ENGINE_UPDATING: &str = "engine.updating";
    pub const ENGINE_RESTARTED: &str = "engine.restarted";
    pub const ENGINE_REACHABILITY_CHANGED: &str = "engine.reachability_changed";
    pub const PTYD_RECONNECTED: &str = "ptyd.reconnected";
    pub const PTYD_LOST: &str = "ptyd.lost";
    pub const PANE_UPDATED: &str = "pane.updated";
    pub const SETTINGS_CHANGED: &str = "settings.changed";
    pub const POWER_CHANGED: &str = "power.changed";
    pub const PROJECT_TRUST_CHANGED: &str = "project.trust_changed";
    pub const PANE_SESSION_STARTED: &str = "pane.session_started";
    pub const PANE_SESSION_RESET: &str = "pane.session_reset";
    pub const PANE_TURN_ENDED: &str = "pane.turn_ended";
    pub const PANE_QUEUED: &str = "pane.queued";
    pub const PANE_PERMISSION_REQUESTED: &str = "pane.permission_requested";
    pub const PANE_PERMISSION_ANSWERED: &str = "pane.permission_answered";
    pub const PANE_ELICITATION_REQUESTED: &str = "pane.elicitation_requested";
    pub const PANE_ELICITATION_ANSWERED: &str = "pane.elicitation_answered";
    pub const PANE_CONFIG_CHANGING: &str = "pane.config_changing";
    pub const PANE_CONFIG_CHANGED: &str = "pane.config_changed";
    pub const PANE_HARNESS_SWITCH_STARTED: &str = "pane.harness_switch_started";
    pub const PANE_HARNESS_SWITCH_DONE: &str = "pane.harness_switch_done";
    pub const PANE_HARNESS_SWITCH_FAILED: &str = "pane.harness_switch_failed";
    pub const PANE_CONFIG_FAILED: &str = "pane.config_failed";
    pub const PANE_SESSION_LOST: &str = "pane.session_lost";
    pub const PANE_NEEDS_LOGIN: &str = "pane.needs_login";
    pub const PANE_AUTH_FINISHED: &str = "pane.auth_finished";
    pub const PANE_UPDATE: &str = "pane.update";
    pub const PANE_MESSAGE: &str = "pane.message";
    pub const PANE_VIEW_CHANGED: &str = "pane.view.changed";
    pub const PANE_COMMANDS_CHANGED: &str = "pane.commands_changed";
    pub const SKILLS_CHANGED: &str = "skills.changed";
    pub const ATTENTION_CHANGED: &str = "attention.changed";
    pub const PANE_QUEUE_PAUSED: &str = "pane.queue.paused";
    pub const PANE_QUEUE_RESUMED: &str = "pane.queue.resumed";
    pub const TASK_CREATED: &str = "task.created";
    pub const TASK_MOVED: &str = "task.moved";
    pub const TASK_CLAIMED: &str = "task.claimed";
    pub const TASK_RELEASED: &str = "task.released";
    pub const TASK_COMMENTED: &str = "task.commented";
    pub const TASK_SUBITEM_CHANGED: &str = "task.subitem_changed";
    pub const TASK_BLOCKED: &str = "task.blocked";
    pub const TASK_UNBLOCKED: &str = "task.unblocked";
    pub const TASK_PHRASE_CHANGED: &str = "task.phrase_changed";
    pub const TASK_UPDATED: &str = "task.updated";
    pub const TASK_ATTENTION: &str = "task.attention";
    pub const LOOP_TICK: &str = "loop.tick";
    pub const LOOP_STOPPED: &str = "loop.stopped";
    pub const USAGE_CHANGED: &str = "usage.changed";
    pub const FILE_CHANGED_ON_DISK: &str = "file.changed_on_disk";
    pub const FILE_SAVED: &str = "file.saved";
    pub const FILE_CONFLICT: &str = "file.conflict";
    pub const FILE_SAVE_FAILED: &str = "file.save_failed";
    pub const LSP_DIAGNOSTICS: &str = "lsp.diagnostics";
    pub const EDITOR_AGENT_CURSOR: &str = "editor.agent_cursor";
    pub const EDITOR_REVIEW_REQUESTED: &str = "editor.review_requested";
    pub const PROJECT_TREE_CHANGED: &str = "project.tree_changed";
    pub const PROJECT_ENTRY_RENAMED: &str = "project.entry_renamed";
    pub const EDITOR_TABS_UPDATED: &str = "editor.tabs_updated";
    pub const SERVERS_LOCAL_CHANGED: &str = "servers.local.changed";
    pub const WEB_NAVIGATED: &str = "web.navigated";
    pub const WEB_CONSOLE_COUNTS: &str = "web.console_counts";
    pub const WEB_AGENT_DRIVING: &str = "web.agent_driving";
    pub const WRITING_CHANGED: &str = "writing.changed";
    pub const AVATAR_CHANGED: &str = "avatar.changed";
    pub const AVATAR_BUILD_PROGRESS: &str = "avatar.build.progress";
    pub const AVATAR_MODELS_CHANGED: &str = "avatar.models.changed";
    pub const AVATAR_MODELS_PROGRESS: &str = "avatar.models.progress";
    pub const MOVE_UPDATED: &str = "move.updated";
    pub const MOVE_PROGRESS: &str = "move.progress";
}
pub mod avatar_build {
    pub const STATE_NONE: &str = "none";
    pub const STATE_BUILDING: &str = "building";
    pub const STATE_READY: &str = "ready";
    pub const STATE_FAILED: &str = "failed";
    /// The states of a build, in the order the contract lists them.
    pub const STATES: [&str; 4] = ["none", "building", "ready", "failed"];
    /// The kinds the program that builds reports.
    pub const PROGRAM_FAILURES: [&str; 16] = [
        "missing_frame",
        "frame_size",
        "no_face",
        "face_too_small",
        "face_too_large",
        "lips_outside",
        "face_near_edge",
        "out_not_empty",
        "model_missing",
        "model_checksum",
        "model_download",
        "package",
        "picture",
        "runtime",
        "unsupported",
        "io",
    ];
    /// The kinds the engine itself finds.
    pub const ENGINE_FAILURES: [&str; 4] = [
        "build_program_missing",
        "build_failed",
        "timed_out",
        "interrupted",
    ];
    /// The kinds the making of the frames adds: the provider's and the picture's.
    pub const FRAME_FAILURES: [&str; 6] = [
        "provider_unknown",
        "provider_settings",
        "provider_key",
        "provider_unreachable",
        "provider_failed",
        "picture_size",
    ];
    /// Every kind a failed build may have.
    pub const FAILURES: [&str; 26] = [
        "missing_frame",
        "frame_size",
        "no_face",
        "face_too_small",
        "face_too_large",
        "lips_outside",
        "face_near_edge",
        "out_not_empty",
        "model_missing",
        "model_checksum",
        "model_download",
        "package",
        "picture",
        "runtime",
        "unsupported",
        "io",
        "build_program_missing",
        "build_failed",
        "timed_out",
        "interrupted",
        "provider_unknown",
        "provider_settings",
        "provider_key",
        "provider_unreachable",
        "provider_failed",
        "picture_size",
    ];
}

pub fn error_code(kind: &ErrorKind) -> i64 {
    match kind {
        ErrorKind::NotFound => -32000,
        ErrorKind::InvalidParams => -32001,
        ErrorKind::Unauthorized => -32002,
        ErrorKind::ForbiddenRole => -32003,
        ErrorKind::PaneBusy => -32004,
        ErrorKind::TaskHasOwner => -32005,
        ErrorKind::TransitionRefused => -32006,
        ErrorKind::StaleVersion => -32007,
        ErrorKind::IdempotencyConflict => -32008,
        ErrorKind::HarnessUnavailable => -32009,
        ErrorKind::NeedsLogin => -32010,
        ErrorKind::CursorTooOld => -32011,
        ErrorKind::ResyncRequired => -32012,
        ErrorKind::SlowConsumer => -32013,
        ErrorKind::ProtocolVersionUnsupported => -32014,
        ErrorKind::DiskFull => -32015,
        ErrorKind::PtydUnavailable => -32016,
        ErrorKind::StaleEngineGeneration => -32017,
        ErrorKind::InternalError => -32018,
        ErrorKind::SnapshotTooLarge => -32019,
        ErrorKind::EngineIdentityChanged => -32020,
        ErrorKind::StaleAttempt => -32021,
        ErrorKind::DependencyCycle => -32022,
        ErrorKind::DependencyOpen => -32023,
        ErrorKind::RateLimited => -32024,
        ErrorKind::StaleReference => -32025,
        ErrorKind::HumanTookOver => -32026,
        ErrorKind::WebHostUnavailable => -32027,
        ErrorKind::NavigationRefused => -32028,
        ErrorKind::WritingKindRefused => -32029,
        ErrorKind::WritingLimitExceeded => -32030,
        ErrorKind::WritingSidecarConflict => -32031,
        ErrorKind::WritingLineNotFound => -32032,
        ErrorKind::WritingSceneNotFound => -32033,
        ErrorKind::WritingSectionRefused => -32034,
        ErrorKind::HarnessSwitchFailed => -32035,
        ErrorKind::AttachmentLimitExceeded => -32036,
        ErrorKind::PlatformUnsupported => -32037,
        ErrorKind::GitUnavailable => -32038,
        ErrorKind::FileNotText => -32039,
        ErrorKind::FileTooLarge => -32040,
        ErrorKind::AdapterNotAcknowledged => -32041,
        ErrorKind::WorkspaceFolderMissing => -32042,
        ErrorKind::PushUnavailable => -32043,
        ErrorKind::InkUnsupported => -32044,
        ErrorKind::InkLanguageUnavailable => -32045,
        ErrorKind::InkLimitExceeded => -32046,
        ErrorKind::InkRecognitionFailed => -32047,
        ErrorKind::PairingCodeInvalid => -32048,
        ErrorKind::TooManyOpenFiles => -32049,
        ErrorKind::MoveRefused => -32050,
        ErrorKind::TerminalOnly => -32051,
        ErrorKind::HarnessBusy => -32052,
        ErrorKind::FolderUnanswered => -32053,
        ErrorKind::SenderUnidentified => -32054,
        ErrorKind::ConnectionLimitReached => -32055,
        ErrorKind::InputLeft => -32056,
        #[cfg(feature = "open-enums")]
        ErrorKind::Unknown => -32018,
    }
}
