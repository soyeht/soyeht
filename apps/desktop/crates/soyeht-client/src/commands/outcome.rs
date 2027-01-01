//! What the engine's answer to a command that fetches something tells the application.

use super::Command;
use crate::{Error, Result, composer::ReturnedPrompt, event::Event, tasks::TaskUpdate};
use serde_json::Value;
use soyeht_protocol::{
    AvatarListResult, EngineReadinessResult, EngineStatusResult, FolderListResult, HarnessInfo,
    HarnessListResult, LoopSetResult, PaneCommandsListResult, PaneCreateResult, PanePromptResult,
    PaneTranscriptResult, ProjectTrustSetResult, SkillsListResult, TaskCreateResult,
    TaskDispatchResult, TaskMoveResult, TaskShowResult, UsageListResult, WorkspaceCreateResult,
};

/// What the engine's answer to `command` tells the application, for the commands that fetch
/// something.
pub fn outcome(command: &Command, result: Value) -> Result<Option<Event>> {
    Ok(match command {
        Command::LoadTranscript { pane_id, .. } | Command::LoadOlder { pane_id, .. } => {
            let page = serde_json::from_value::<PaneTranscriptResult>(result)?;
            // A page is of the conversation held at the epoch the command carries.
            let (newest, epoch) = match command {
                Command::LoadTranscript { epoch, .. } => (true, *epoch),
                Command::LoadOlder { epoch, .. } => (false, *epoch),
                _ => (false, 0),
            };
            Some(Event::Transcript {
                pane_id: pane_id.clone(),
                items: page.items,
                next_cursor: page.next_cursor,
                newest,
                epoch,
            })
        }
        Command::Prompt {
            pane_id,
            typed: Some(typed),
            ..
        } => serde_json::from_value::<PanePromptResult>(result)
            // ignored: an answer that cannot be read is no failure, the engine has the message.
            .ok()
            .map(|taken| Event::PromptTaken {
                pane_id: pane_id.clone(),
                typed: typed.clone(),
                prompt_id: taken.prompt_id,
            }),
        Command::RemoveQueued {
            pane_id,
            take_back: Some(typed),
            ..
        } => given_back(pane_id, typed, &result),
        Command::ResetConversation { pane_id } => Some(Event::ConversationStartedOver {
            pane_id: pane_id.clone(),
        }),
        Command::LoadTask { .. } => Some(Event::Task(TaskUpdate::Detail(Box::new(
            serde_json::from_value::<TaskShowResult>(result)?,
        )))),
        Command::CreateTask { ticket, .. } => {
            let created = serde_json::from_value::<TaskCreateResult>(result)?;
            Some(Event::TaskPane {
                task: created.task,
                ticket: *ticket,
                pane_id: created.pane_id,
            })
        }
        // Both answer with the task as it is now, and nothing else.
        Command::MoveTask { .. } | Command::UnblockTask { .. } => Some(Event::Task(
            TaskUpdate::Moved(serde_json::from_value::<TaskMoveResult>(result)?.task),
        )),
        Command::DispatchTask { ticket, .. } => {
            let dispatched = serde_json::from_value::<TaskDispatchResult>(result)?;
            Some(Event::TaskPane {
                task: dispatched.task,
                ticket: *ticket,
                pane_id: Some(dispatched.pane_id),
            })
        }
        Command::CommentTask { ticket, .. } => Some(Event::TaskCommented { ticket: *ticket }),
        Command::SetLoop {
            pane_id, ticket, ..
        } => Some(Event::LoopSet {
            pane_id: pane_id.clone(),
            config: serde_json::from_value::<LoopSetResult>(result)?.config,
            ticket: *ticket,
        }),
        Command::LoadUsage => Some(Event::Usage(
            serde_json::from_value::<UsageListResult>(result)?.providers,
        )),
        Command::LoadAvatars => Some(Event::Avatars(serde_json::from_value::<AvatarListResult>(
            result,
        )?)),
        Command::LoadReadiness => Some(Event::Readiness(serde_json::from_value::<
            EngineReadinessResult,
        >(result)?)),
        Command::LoadSupervisor => {
            let status = serde_json::from_value::<EngineStatusResult>(result)?;
            Some(Event::Supervisor {
                connected: status.ptyd.connected,
                keeps_running_after_logout: status.keeps_running_after_logout,
            })
        }
        Command::LoadSkills { workspace_id } => Some(Event::Skills {
            workspace_id: workspace_id.clone(),
            listing: serde_json::from_value::<SkillsListResult>(result)?,
        }),
        Command::CreateSkill { ticket, .. } => Some(Event::SkillCreated { ticket: *ticket }),
        Command::LoadCommands { pane_id } => Some(Event::PaneCommands {
            pane_id: pane_id.clone(),
            items: serde_json::from_value::<PaneCommandsListResult>(result)?.items,
        }),
        Command::ListFolder { ticket, .. } => Some(Event::FolderListed {
            ticket: *ticket,
            listing: serde_json::from_value::<FolderListResult>(result)?,
        }),
        Command::CreateWorkspace { ticket, .. } => Some(Event::WorkspaceOpened {
            ticket: *ticket,
            workspace: serde_json::from_value::<WorkspaceCreateResult>(result)?.workspace,
        }),
        Command::SetProjectTrust { .. } => {
            let set = serde_json::from_value::<ProjectTrustSetResult>(result)?;
            Some(Event::ProjectTrust {
                workspace_ids: set.workspace_ids,
                trust: set.trust,
            })
        }
        Command::CreateTerminal { ticket, .. }
        | Command::CreateAgent { ticket, .. }
        | Command::OpenWeb { ticket, .. } => Some(Event::Opened {
            ticket: *ticket,
            pane_id: serde_json::from_value::<PaneCreateResult>(result)?.pane_id,
        }),
        Command::SetLayout { .. } => command.layout_answer(true),
        _ => command.terminal_message_call(None),
    })
}

/// The text of a message the person took out of the queue, for the pane's composer, only when
/// the engine removed it.
fn given_back(pane_id: &str, typed: &str, result: &Value) -> Option<Event> {
    (result.get("removed").and_then(Value::as_bool) == Some(true)).then(|| {
        Event::PromptReturned(ReturnedPrompt {
            pane_id: pane_id.to_owned(),
            typed: typed.to_owned(),
            attachments: Vec::new(),
        })
    })
}

/// A page of the harness list: its harnesses, where the next page starts, and the engine's
/// trouble with the machine's environment.
type HarnessPage = (
    Vec<HarnessInfo>,
    Option<String>,
    Option<soyeht_protocol::HarnessEnvironmentIssue>,
);

/// One page of the harness list (`paging` reads them all).
pub(crate) fn harness_page(result: Value) -> Result<HarnessPage> {
    serde_json::from_value::<HarnessListResult>(result)
        .map(|list| (list.items, list.next_cursor, list.environment_issue))
        .map_err(Error::from)
}
