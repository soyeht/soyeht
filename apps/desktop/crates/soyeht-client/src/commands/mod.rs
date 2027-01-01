//! What the user can ask of the engine, and the typed protocol requests that carry it out.

mod agents;
mod coalesce;
mod outcome;
mod panes;
mod tasks;
mod web;
mod workspaces;

use crate::{
    attachments::{Draft, Upload},
    avatar_settings::Command as AvatarCommand,
    composer::ReturnedPrompt,
    editor::EditorCommand,
    event::{Event, PackageOutcome, PackageReport},
    keep_awake::Command as KeepAwakeCommand,
    pairing::Command as PairingCommand,
    preference_requests,
    writing::Command as WritingCommand,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::Value;
use soyeht_protocol::{
    AgentPaneRole, LoopStopWhen, PaneInputParams, ProjectTrustChoice, Request, TaskExecutor,
    TaskPriority, TaskState, UsageProvider, WebNavigationAction, WorkspacePaneLayoutEnvelope,
    client_policy,
};
use uuid::Uuid;

pub use coalesce::coalesce;
pub(crate) use outcome::harness_page;
pub use outcome::outcome;

/// Raw input goes out in pieces of the contract's size, as on the Mac client.
pub const INPUT_CHUNK_BYTES: usize = client_policy::TERMINAL_INPUT_CHUNK_BYTES;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Input {
        pane_id: String,
        bytes: Vec<u8>,
    },
    Resize {
        pane_id: String,
        rows: u16,
        cols: u16,
    },
    /// Take the size of a terminal pane back from the device holding it (`pane.size.release`).
    ReleaseSize {
        pane_id: String,
    },
    /// Paste a waiting agent message into a terminal pane's input line (`pane.message.paste`).
    PasteTerminalMessage {
        pane_id: String,
        message_id: String,
        ticket: u64,
    },
    /// Dismiss one message or all messages from a sender on a terminal pane
    /// (`pane.message.dismiss`).
    DismissTerminalMessage {
        pane_id: String,
        message_id: Option<String>,
        source_pane_id: Option<String>,
        ticket: u64,
    },
    Subscribe {
        pane_id: String,
    },
    Focus {
        pane_id: String,
    },
    CreateTerminal {
        workspace_id: String,
        /// The harness the terminal runs (see `new_terminal::offered`); `None` is a plain shell.
        harness: Option<String>,
        /// The folder the shell starts in; `None` is the workspace's folder.
        cwd: Option<String>,
        /// The size `(rows, columns)` its view will have, which the window fills in
        /// (`State::new_terminal_room`): the program writes its first lines for it. `None` is the
        /// engine's default.
        size: Option<(u16, u16)>,
        /// Names this request in the answer (`Event::Opened`, `Event::OpenFailed`).
        ticket: u64,
    },
    ClosePane {
        pane_id: String,
    },
    /// A new web pane, on `url` when there is one.
    OpenWeb {
        workspace_id: String,
        url: Option<String>,
        incognito: bool,
        ticket: u64,
    },
    /// Send a web pane to an address, or back, forward or again. The engine checks the address
    /// and asks this client's web host to go there, as it does for an agent.
    NavigateWeb {
        pane_id: String,
        url: Option<String>,
        action: Option<WebNavigationAction>,
    },
    /// Tell the engine where the page of a web pane is, after it has loaded.
    ReportWebPage {
        pane_id: String,
        generation: u64,
        url: String,
        title: String,
    },
    /// A new agent pane running `harness`, started with the harness's own defaults.
    CreateAgent {
        workspace_id: String,
        harness: String,
        /// The package the person was told the harness downloads unchecked
        /// (`harness_picker::acknowledged_package`), which the engine needs to start it.
        acknowledged: Option<String>,
        /// The folder the agent works in; `None` is the workspace's folder.
        cwd: Option<String>,
        ticket: u64,
    },
    /// Make a workspace of the folder at `path`. The answer (`Event::WorkspaceOpened`) carries
    /// the ticket.
    CreateWorkspace {
        name: String,
        path: String,
        ticket: u64,
    },
    RenameWorkspace {
        workspace_id: String,
        name: String,
    },
    /// The folders of the engine's machine (`folder.list`): those of the folder `name` inside
    /// `path`, both optional. The answer (`Event::FolderListed`) carries the ticket.
    ListFolder {
        path: Option<String>,
        name: Option<String>,
        ticket: u64,
    },
    RenamePane {
        pane_id: String,
        name: String,
    },
    /// Send the person's message, and the files attached to it, to an agent.
    Prompt {
        pane_id: String,
        /// What the engine is sent: the typed line, with a `/skill` turned into the prompt the
        /// harness understands.
        text: String,
        attachments: Vec<Draft>,
        /// What the composer held when the message was sent, exactly as it was typed. When the
        /// engine does not take the message it comes back to the composer
        /// (`Event::PromptReturned`); `None` for a message that did not come from a composer.
        typed: Option<String>,
    },
    /// Stop the running turn.
    Cancel {
        pane_id: String,
    },
    /// The newest page of an agent's transcript; `epoch` is the pane's read epoch when it was
    /// asked for.
    LoadTranscript {
        pane_id: String,
        epoch: u64,
    },
    /// The page of an agent's transcript before the one starting at `before`.
    LoadOlder {
        pane_id: String,
        before: String,
        /// The pane's read epoch when it was asked for.
        epoch: u64,
    },
    /// The messages waiting for an agent, all of their pages.
    LoadQueue {
        pane_id: String,
    },
    LoadUsage,
    /// Fetch the avatar library and the avatar each workspace has.
    LoadAvatars,
    /// Bring the package of an avatar to this device (`avatar_package`). It has threads of its
    /// own: a package takes many requests, and the queue must not wait for them.
    FetchAvatarPackage(Box<soyeht_protocol::Avatar>),
    /// Remove the packages of the avatars that are not in the library.
    KeepAvatarPackages(Vec<String>),
    /// Remove the package of an avatar that was deleted.
    ForgetAvatarPackage(String),
    /// Ask the usage readers for a fresh reading, of one provider or of all.
    RefreshUsage {
        provider: Option<UsageProvider>,
    },
    /// Fetch the agent harnesses the engine can start. `rescan` reads the login-shell environment
    /// again first.
    LoadHarnesses {
        rescan: bool,
    },
    /// Fetch the models and options a harness offers before a pane runs it.
    LoadCatalogue {
        harness: String,
    },
    /// Fetch the settings Preferences shows: the default harness and the default permission mode
    /// of each of `harnesses`.
    LoadPreferences {
        harnesses: Vec<String>,
    },
    /// Fetch the skills every harness loads: the user's with `None`, or the user's and those of
    /// the workspace.
    LoadSkills {
        workspace_id: Option<String>,
    },
    /// Fetch the commands the pane's harness advertised, for the composer's "/" list.
    LoadCommands {
        pane_id: String,
    },
    /// Ask the engine which of the programs the app needs this machine has.
    LoadReadiness,
    /// Ask the engine whether it has its link to the supervisor of the terminals.
    LoadSupervisor,
    /// Make a skill of the user's: its folder with a `SKILL.md`.
    CreateSkill {
        name: String,
        description: String,
        instructions: String,
        ticket: u64,
    },
    DeleteSkill {
        name: String,
    },
    /// Make `harness` the one new agents start with.
    SetPreferredHarness {
        harness: String,
    },
    /// The permission mode new panes of `harness` start in; `None` keeps the harness's own.
    SetDefaultMode {
        harness: String,
        mode: Option<String>,
    },
    /// Ask the agent to forget its account; it then asks for a sign-in again.
    SignOut {
        pane_id: String,
    },
    /// Choose a value of one of the pane's agent options (model, effort, permission mode).
    SetConfig {
        pane_id: String,
        config_id: String,
        value: String,
    },
    /// Restart the pane on `harness` and hand the conversation over. No model or effort leaves
    /// the choice to the harness.
    SwitchHarness {
        pane_id: String,
        harness: String,
        /// As in `CreateAgent`.
        acknowledged: Option<String>,
        model: Option<String>,
        effort: Option<String>,
    },
    AnswerPermission {
        pane_id: String,
        request_id: String,
        option_id: String,
    },
    /// All the tasks of a workspace, every page of them.
    LoadTasks {
        workspace_id: String,
    },
    /// One task with its subitems, comments, attempts and history.
    LoadTask {
        workspace_id: String,
        task_id: String,
    },
    CreateTask {
        task: Box<NewTask>,
        /// Names the pane the request opens when it dispatches (`Event::TaskPane`).
        ticket: u64,
    },
    MoveTask {
        workspace_id: String,
        task_id: String,
        state: TaskState,
        reason: String,
    },
    /// Hand a task to an agent in a new pane.
    DispatchTask {
        workspace_id: String,
        task_id: String,
        preset: TaskExecutor,
        ticket: u64,
    },
    /// Lift the block on a task. Its answer and its failure are those of a move.
    UnblockTask {
        workspace_id: String,
        task_id: String,
    },
    /// Write a person's comment on a task; the answer carries `ticket` (`Event::TaskCommented`).
    CommentTask {
        workspace_id: String,
        task_id: String,
        text: String,
        ticket: u64,
    },
    /// Start, change or stop the pane's loop.
    SetLoop {
        pane_id: String,
        prompt: String,
        interval: u32,
        max_rounds: u32,
        stop_when: LoopStopWhen,
        enabled: bool,
        ticket: u64,
    },
    SetRole {
        pane_id: String,
        role: AgentPaneRole,
    },
    /// Tell the engine the person has a draft in the pane's composer (or has not any more), so
    /// that a loop never sends over it.
    SetDraft {
        pane_id: String,
        active: bool,
    },
    /// Take a message out of the queue of messages waiting for an agent.
    RemoveQueued {
        pane_id: String,
        prompt_id: String,
        /// The text that goes back to the composer once the engine let go of the message.
        take_back: Option<String>,
    },
    ResumeQueue {
        pane_id: String,
    },
    /// Start the avatar pane's conversation over, once the person confirmed it.
    ResetConversation {
        pane_id: String,
    },
    /// Answer the agent's question with the fields the person filled in, or decline it.
    AnswerElicitation {
        pane_id: String,
        request_id: String,
        fields: Option<Value>,
        cancel: bool,
    },
    /// Start signing in with one of the methods the agent offers.
    StartSignIn {
        pane_id: String,
        method_id: Option<String>,
    },
    CancelSignIn {
        pane_id: String,
    },
    SetLayout {
        workspace_id: String,
        layout: WorkspacePaneLayoutEnvelope,
    },
    CloseWorkspace {
        workspace_id: String,
    },
    /// The person's answer to "Trust this folder?": the engine sets it for every workspace that
    /// shares the folder and tells each (`Event::ProjectTrust`).
    SetProjectTrust {
        workspace_id: String,
        trust: ProjectTrustChoice,
    },
    /// What the person does in an editor pane.
    Editor(EditorCommand),
    /// What a writing pane and the lists of the sections ask of the engine.
    Writing(WritingCommand),
    /// What the pairing sheet and the list of devices ask of the engine.
    Pairing(PairingCommand),
    /// What the switch that keeps the computer awake, and its battery floor, ask of the engine.
    KeepAwake(KeepAwakeCommand),
    /// What the avatar screen of a workspace asks of the engine.
    Avatar(AvatarCommand),
}

/// What the new-task form asks the engine to create.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTask {
    pub workspace_id: String,
    pub title: String,
    pub description: String,
    pub how_to_verify: Option<String>,
    pub must_not_change: String,
    pub executor: Option<TaskExecutor>,
    pub priority: TaskPriority,
    pub create_worktree: bool,
    pub dependencies: Vec<String>,
    /// Dispatch it to an agent as soon as it exists.
    pub dispatch: bool,
    /// The harness race this task belongs to (contract 30), when it was made for one.
    pub race_id: Option<String>,
}

pub(crate) fn key() -> String {
    Uuid::new_v4().to_string()
}

pub fn input_request(pane_id: &str, bytes: &[u8]) -> Request {
    Request::PaneInput(PaneInputParams {
        pane_id: pane_id.to_owned(),
        bytes: STANDARD.encode(bytes),
        idempotency_key: key(),
    })
}

/// The single request a command needs. Input is sent in pieces by the caller.
pub fn request(command: &Command) -> Option<Request> {
    preference_requests::request(command)
        .or_else(|| panes::request(command))
        .or_else(|| web::request(command))
        .or_else(|| workspaces::request(command))
        .or_else(|| tasks::request(command))
        .or_else(|| agents::request(command))
}

/// The bytes a command sends as binary frames before its request.
pub fn uploads(command: &Command) -> Vec<Upload> {
    match command {
        Command::Prompt { attachments, .. } => attachments
            .iter()
            .filter_map(|draft| draft.wire().1)
            .collect(),
        _ => Vec::new(),
    }
}

impl Command {
    /// The request that opens a pane names it, so the answer can be matched to it.
    pub fn ticket(&self) -> Option<u64> {
        match self {
            Self::CreateTerminal { ticket, .. }
            | Self::CreateAgent { ticket, .. }
            | Self::OpenWeb { ticket, .. }
            | Self::CreateWorkspace { ticket, .. }
            | Self::CreateTask { ticket, .. }
            | Self::DispatchTask { ticket, .. }
            | Self::CommentTask { ticket, .. }
            | Self::CreateSkill { ticket, .. }
            | Self::SetLoop { ticket, .. } => Some(*ticket),
            _ => None,
        }
    }

    /// What the application learns when this command fails for `error`, so that it stops waiting
    /// for the answer.
    pub fn failure(&self, error: &crate::Error) -> Option<Event> {
        match self {
            Self::Editor(editor) => crate::editor::commands::refused(editor, error)
                .or_else(|| crate::editor::commands::failure(editor, error)),
            Self::Writing(writing) => writing.failure(),
            // The lists say so and offer to read again; the failure is reported too. A read the
            // queue refused is no answer: `Engine::send_for` has said it.
            // Every read counted must be answered, here or by the worker: one lost answer would
            // drop every later list of that machine.
            Self::LoadHarnesses { .. } => {
                (!matches!(error, crate::Error::Busy)).then_some(Event::HarnessesFailed)
            }
            Self::ListFolder { ticket, .. } => Some(Event::FolderListFailed {
                ticket: *ticket,
                // The worker says it again with what it knows of the machine.
                why: crate::folder_picker::why(error, false),
            }),
            Self::SetProjectTrust { .. } => Some(Event::ProjectTrustFailed {
                refusal: match error {
                    crate::Error::Remote(refusal)
                        if refusal.data.kind == soyeht_protocol::ErrorKind::ForbiddenRole
                            && !refusal.message.is_empty() =>
                    {
                        Some(refusal.message.clone())
                    }
                    _ => None,
                },
            }),
            // A switch that started and failed is told by its own event, in the pane.
            Self::SwitchHarness { pane_id, .. } => match error {
                crate::Error::Remote(refusal)
                    if refusal.data.kind == soyeht_protocol::ErrorKind::HarnessSwitchFailed =>
                {
                    None
                }
                _ => Some(Event::SwitchRefused {
                    pane_id: pane_id.clone(),
                    cause: soyeht_platform::log::Failure::failure_kind(error),
                    reason: error.to_string(),
                }),
            },
            Self::LoadTask {
                workspace_id,
                task_id,
            } => Some(Event::TaskLoadFailed {
                workspace_id: workspace_id.clone(),
                task_id: task_id.clone(),
                reason: error.to_string(),
            }),
            Self::MoveTask {
                workspace_id,
                task_id,
                ..
            }
            | Self::UnblockTask {
                workspace_id,
                task_id,
            } => Some(Event::TaskMoveFailed {
                workspace_id: workspace_id.clone(),
                task_id: task_id.clone(),
            }),
            Self::Pairing(pairing) => Some(Event::Pairing(pairing.failure(error))),
            Self::Avatar(avatar) => Some(Event::Avatar(avatar.failure(error))),
            Self::KeepAwake(power) => power.failure().map(Event::KeepAwake),
            // Whatever the reason (a refusal, no answer in time, a connection that went, a queue
            // that was full), the engine did not take the message: it goes back to its composer.
            Self::Prompt {
                pane_id,
                attachments,
                typed: Some(typed),
                ..
            } => Some(Event::PromptReturned(ReturnedPrompt {
                pane_id: pane_id.clone(),
                typed: typed.clone(),
                attachments: attachments.clone(),
            })),
            Self::RemoveQueued {
                pane_id, prompt_id, ..
            } => Some(Event::RemovalFailed {
                pane_id: pane_id.clone(),
                prompt_id: prompt_id.clone(),
            }),
            Self::LoadTranscript { pane_id, .. } => Some(Event::TranscriptFailed {
                pane_id: pane_id.clone(),
            }),
            // The arrangement on screen goes back to the stored one, and the person is told.
            Self::SetLayout { .. } => self.layout_answer(false),
            Self::FetchAvatarPackage(avatar) => Some(Event::AvatarPackage(PackageReport {
                avatar_id: avatar.avatar_id.clone(),
                outcome: PackageOutcome::Failed,
            })),
            Self::NavigateWeb {
                pane_id,
                url: Some(url),
                ..
            } => Some(Event::WebNavigateFailed {
                pane_id: pane_id.clone(),
                url: url.clone(),
            }),
            _ => self.terminal_message_call(Some(error.to_string())),
        }
    }

    /// Whether the engine stored an arrangement of panes; none for any other command.
    fn layout_answer(&self, stored: bool) -> Option<Event> {
        let Self::SetLayout { workspace_id, .. } = self else {
            return None;
        };
        Some(Event::LayoutAnswered {
            workspace_id: workspace_id.clone(),
            stored,
        })
    }

    /// How the Paste or Dismiss of a terminal message ended; none for any other command.
    fn terminal_message_call(&self, failure: Option<String>) -> Option<Event> {
        let (Self::PasteTerminalMessage {
            pane_id, ticket, ..
        }
        | Self::DismissTerminalMessage {
            pane_id, ticket, ..
        }) = self
        else {
            return None;
        };
        Some(Event::TerminalMessageCall {
            pane_id: pane_id.clone(),
            ticket: *ticket,
            failure,
        })
    }

    /// Whether `error` is shown where it happened, so that the problem banner shows nothing of
    /// its own: in the pane of a file the engine refused as text, or by the command's own
    /// failure event (a layout the engine refused says so in its message).
    pub fn failure_is_shown_in_place(&self, error: &crate::Error) -> bool {
        matches!(
            self,
            Self::SetLayout { .. }
                | Self::SwitchHarness { .. }
                | Self::PasteTerminalMessage { .. }
                | Self::DismissTerminalMessage { .. }
                | Self::SetProjectTrust { .. }
                | Self::ListFolder { .. }
                | Self::Pairing(_)
                | Self::Avatar(_)
        ) || matches!(self, Self::Editor(crate::editor::EditorCommand::Find { .. }))
            // The find bar says why a search has no count.
            || matches!(self, Self::KeepAwake(power) if power.failure_is_shown_in_place())
            || matches!(self, Self::Writing(writing) if writing.failure_is_shown_in_place())
            || matches!(self, Self::Editor(editor) if crate::editor::commands::refused(editor, error).is_some())
            // The pane's line says that nothing was discarded.
            || matches!(self, Self::Editor(crate::editor::EditorCommand::Current { .. }))
            || matches!(self, Self::Editor(write @ crate::editor::EditorCommand::Write { .. })
                if write.failure_is_shown_by_the_pane(error))
            // The pane was closed while its subscription waited: there is nothing left to say.
            || matches!((self, error), (Self::Subscribe { .. }, crate::Error::Remote(refusal))
                if refusal.data.kind == soyeht_protocol::ErrorKind::NotFound)
    }

    /// The wait before the command is sent, when it has one.
    pub(crate) fn delay(&self) -> Option<std::time::Duration> {
        match self {
            Self::Editor(editor) => editor.delay(),
            _ => None,
        }
    }

    /// The worker that runs the command. Typing has its own lane so it never waits behind any
    /// other command. A subscription has one too: fifty of them follow a reconnection and must not
    /// delay what the person does, and a new terminal must not wait behind a slow fetch. A folder
    /// listing has one because it can wait seconds on a question on the engine's screen.
    pub(crate) fn lane(&self) -> Lane {
        match self {
            Self::Input { .. } => Lane::Input,
            Self::Subscribe { .. } => Lane::Streams,
            Self::ListFolder { .. } => Lane::Listings,
            _ if self.is_background() => Lane::Fetches,
            _ => Lane::Commands,
        }
    }

    /// Fetches that the interface does not wait on. They run apart from what the person does, so a
    /// burst of them never delays it.
    pub fn is_background(&self) -> bool {
        matches!(
            self,
            Self::LoadTranscript { .. }
                | Self::LoadTasks { .. }
                | Self::LoadTask { .. }
                | Self::LoadOlder { .. }
                | Self::LoadQueue { .. }
                | Self::LoadUsage
                | Self::LoadAvatars
                | Self::FetchAvatarPackage(_)
                | Self::KeepAvatarPackages(_)
                | Self::ForgetAvatarPackage(_)
                | Self::LoadHarnesses { .. }
                | Self::LoadCatalogue { .. }
                | Self::LoadPreferences { .. }
                | Self::LoadSkills { .. }
                | Self::LoadCommands { .. }
                | Self::LoadReadiness
                | Self::LoadSupervisor
        ) || matches!(self, Self::Editor(editor) if editor.is_background())
            || matches!(self, Self::Writing(writing) if writing.is_background())
    }
}

/// Which of a connection's workers runs a command; each takes its own in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lane {
    Input,
    Commands,
    Streams,
    Fetches,
    Listings,
}

#[cfg(test)]
mod tests;
