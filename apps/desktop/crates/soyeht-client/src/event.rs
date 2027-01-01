use crate::{
    catalogue::Catalogue, composer::ReturnedPrompt, editor::EditorEvent, pairing,
    preferences::Preferences, snapshot::Snapshot, streams::StreamOutput, tasks::TaskUpdate,
    writing::WritingEvent,
};
use serde_json::Value;
use soyeht_protocol::{
    AgentCommand, AvatarListResult, EngineReadinessResult, EventName, FolderListResult,
    HarnessEnvironmentIssue, HarnessInfo, LoopConfig, ProjectTrust, PromptItem, SkillsListResult,
    Task, TranscriptMessage, UsageReading, Workspace,
};

/// What the connection tells the application, in the order it happened.
#[derive(Debug, Clone)]
pub enum Event {
    /// A connection is established; this is the whole engine state to start from.
    Connected(Snapshot),
    /// The connection ended. The supervisor is already reconnecting.
    Disconnected(String),
    /// A route to a machine ended, and why (contract 22, section 4.5). It comes before the
    /// `Disconnected` of the same end.
    RouteEnded(crate::machines::RouteEnd),
    /// A connection was closed, with nothing said to the engine, because of which engine answered
    /// (contract 22, section 3). It comes before the `Disconnected` of the same end.
    Held(crate::machines::Held),
    /// What a remote engine calls its machine (`welcome.machine`), sent after `Connected`.
    Machine(soyeht_protocol::EngineMachine),
    /// No engine answered and the window is starting one (`autostart`).
    Starting,
    /// A notification the engine pushed after the snapshot.
    Notification { name: EventName, params: Value },
    /// Output of a subscribed terminal.
    Terminal(StreamOutput),
    /// A request the user asked for failed. `cause` is the failure's kind for the log
    /// (`soyeht_platform::log::Failure`); `message` is for the person alone.
    Problem { cause: String, message: String },
    /// An agent pane's transcript, as the engine holds it.
    Transcript {
        pane_id: String,
        items: Vec<TranscriptMessage>,
        /// Where the page before this one starts, when the engine has earlier messages.
        next_cursor: Option<String>,
        /// Whether this is the newest page (asked for without a cursor), which holds what was
        /// said last, rather than a page of earlier messages.
        newest: bool,
        /// The read epoch of the pane when the page was asked for (`Command::LoadTranscript`,
        /// `LoadOlder`): a page asked for before the pane was read again does not cover that read,
        /// and one asked for before its conversation was replaced is dropped.
        epoch: u64,
    },
    /// The engine started the conversation of `pane_id` over, as `Command::ResetConversation`
    /// asked.
    ConversationStartedOver { pane_id: String },
    /// What the engine told about the tasks.
    Task(TaskUpdate),
    /// A task a request created or dispatched, with the pane it opened for it, if any.
    TaskPane {
        task: Task,
        ticket: u64,
        pane_id: Option<String>,
    },
    /// The loop the engine accepted for a pane.
    LoopSet {
        pane_id: String,
        config: LoopConfig,
        ticket: u64,
    },
    /// The messages waiting for an agent pane, as the engine holds them.
    Queue {
        pane_id: String,
        items: Vec<PromptItem>,
        paused: bool,
    },
    /// The pane a request to open one (`Command::CreateTerminal`, `CreateAgent`) created.
    Opened { ticket: u64, pane_id: String },
    /// The folders of the engine's machine that `Command::ListFolder` asked for.
    FolderListed {
        ticket: u64,
        listing: FolderListResult,
    },
    /// The folders `ticket` asked for could not be listed, with the words of why.
    FolderListFailed { ticket: u64, why: &'static str },
    /// The workspace a request to open a folder (`Command::CreateWorkspace`) made.
    WorkspaceOpened { ticket: u64, workspace: Workspace },
    /// The engine did not take a message sent from the composer of `pane_id` (`Command::Prompt`):
    /// what was typed and the files attached to it, to put back.
    PromptReturned(ReturnedPrompt),
    /// The engine took a message sent from the composer of `pane_id`, as its prompt `prompt_id`.
    PromptTaken {
        pane_id: String,
        typed: String,
        prompt_id: String,
    },
    /// The request to take a waiting message out of the queue (`Command::RemoveQueued`) failed.
    RemovalFailed { pane_id: String, prompt_id: String },
    /// The read of the newest page of an agent pane's transcript (`Command::LoadTranscript`)
    /// failed, for whatever reason: a read that something waits on is asked for again.
    TranscriptFailed { pane_id: String },
    /// The request to open a pane that `ticket` names failed.
    OpenFailed { ticket: u64 },
    /// The engine did not take a request to switch a pane's agent, so no switch started.
    SwitchRefused {
        pane_id: String,
        cause: String,
        reason: String,
    },
    /// The Paste or Dismiss that `ticket` names ended, with what to say when it failed.
    TerminalMessageCall {
        pane_id: String,
        ticket: u64,
        failure: Option<String>,
    },
    /// Whether the engine stored the arrangement of a workspace (`Command::SetLayout`).
    LayoutAnswered { workspace_id: String, stored: bool },
    /// The usage of every provider.
    Usage(Vec<UsageReading>),
    /// The avatar library and the avatar each workspace has.
    Avatars(AvatarListResult),
    /// What became of the package of an avatar a window has to have.
    AvatarPackage(PackageReport),
    /// A removal or a prune of packages was not carried out: another engine of the client keeps
    /// the folder (contract 22, section 7).
    AvatarPackagesKeptElsewhere,
    /// The agent harnesses the engine can start, and what kept it from reading the machine's
    /// environment to find them.
    Harnesses(Vec<HarnessInfo>, Option<HarnessEnvironmentIssue>),
    /// The harnesses could not be read (`Command::LoadHarnesses`): the list already held stays.
    HarnessesFailed,
    /// The models and options a harness offers.
    Catalogue {
        harness: String,
        catalogue: Catalogue,
    },
    /// The models of a harness could not be read.
    CatalogueFailed { harness: String, reason: String },
    /// The skills every harness loads: the user's alone, or with those of a workspace.
    Skills {
        workspace_id: Option<String>,
        listing: SkillsListResult,
    },
    /// The skill `ticket` asked for was created.
    SkillCreated { ticket: u64 },
    /// The commands an agent pane's harness advertised.
    PaneCommands {
        pane_id: String,
        items: Vec<AgentCommand>,
    },
    /// What the engine says this machine has of what the app needs.
    Readiness(EngineReadinessResult),
    /// Whether the engine has its link to the supervisor of the terminals.
    Supervisor {
        connected: bool,
        /// Whether the engine and what it holds go on when the account's last session ends
        /// (`engine.status`); none while the engine has not found out.
        keeps_running_after_logout: Option<bool>,
    },
    /// The settings Preferences shows.
    Preferences(Preferences),
    /// The engine's answer to a request to trust, or restrict, the folder of a workspace.
    ProjectTrust {
        workspace_ids: Vec<String>,
        trust: ProjectTrust,
    },
    /// The request to set the trust of a folder failed. `refusal` is the engine's own sentence when
    /// it refused the role: it could not tell this app from another program, so the answer is never
    /// kept, and the person is told why.
    ProjectTrustFailed { refusal: Option<String> },
    /// A request to load a task's detail (`Command::LoadTask`) failed.
    TaskLoadFailed {
        workspace_id: String,
        task_id: String,
        reason: String,
    },
    /// A request to move a task failed: nothing waits for its answer any more.
    TaskMoveFailed {
        workspace_id: String,
        task_id: String,
    },
    /// The engine accepted the comment sent under `ticket`; the comment itself arrives by event.
    TaskCommented { ticket: u64 },
    /// A request to send a web pane to `url` (`Command::NavigateWeb`) failed.
    WebNavigateFailed { pane_id: String, url: String },
    /// What the engine told an editor pane.
    Editor(EditorEvent),
    /// What the engine told the writing panes and the lists of their sections.
    Writing(WritingEvent),
    /// The engine's answer to what the pairing sheet asked, or why it gave none.
    Pairing(pairing::Event),
    /// What the engine said about the lock that keeps the computer awake.
    KeepAwake(crate::keep_awake::Event),
    /// What the engine answered the avatar screen, or why it did not.
    Avatar(crate::avatar_settings::Event),
}

/// What became of the package of one avatar.
#[derive(Debug, Clone, PartialEq)]
pub struct PackageReport {
    pub avatar_id: String,
    pub outcome: PackageOutcome,
}

/// What became of an avatar's package here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageOutcome {
    /// The package is new on this device.
    Kept,
    /// The package was taken away from this device: the engine holds it no more.
    Forgotten,
    /// The device had it already.
    Unchanged,
    /// It was not brought; the next change of the avatar asks again.
    Failed,
}
