//! The requests of a pane: its size, focus, prompts, transcript, options and permissions.

use super::{Command, key};
use soyeht_protocol::{
    AvatarListParams, ConfigValue, PaneCancelParams, PaneCloseParams, PaneCommandsListParams,
    PaneConfigSetParams, PaneCreateParams, PaneFocusParams, PaneHarnessSwitchParams,
    PaneMessageDismissParams, PaneMessagePasteParams, PaneMode, PanePermissionAnswerParams,
    PanePromptParams, PaneRenameParams, PaneResizeParams, PaneSizeReleaseParams,
    PaneStreamSubscribeParams, PaneTranscriptParams, PromptOrigin, ReplayFrom, Request,
    TailSelector, UsageListParams, client_policy,
};

/// The request a command of a pane needs, or `None` when it is not one of these.
pub(super) fn request(command: &Command) -> Option<Request> {
    Some(match command {
        Command::Resize {
            pane_id,
            rows,
            cols,
        } => Request::PaneResize(PaneResizeParams {
            pane_id: pane_id.clone(),
            cols: u32::from(*cols),
            rows: u32::from(*rows),
            idempotency_key: key(),
        }),
        Command::ReleaseSize { pane_id } => Request::PaneSizeRelease(PaneSizeReleaseParams {
            pane_id: pane_id.clone(),
            idempotency_key: key(),
        }),
        Command::PasteTerminalMessage {
            pane_id,
            message_id,
            ..
        } => Request::PaneMessagePaste(PaneMessagePasteParams {
            pane_id: pane_id.clone(),
            message_id: message_id.clone(),
            idempotency_key: key(),
        }),
        Command::DismissTerminalMessage {
            pane_id,
            message_id,
            source_pane_id,
            ..
        } => Request::PaneMessageDismiss(PaneMessageDismissParams {
            pane_id: pane_id.clone(),
            message_id: message_id.clone(),
            source_pane_id: source_pane_id.clone(),
            idempotency_key: key(),
        }),
        Command::Subscribe { pane_id } => Request::PaneStreamSubscribe(PaneStreamSubscribeParams {
            pane_id: pane_id.clone(),
            from: ReplayFrom::V0(TailSelector::Tail),
        }),
        Command::Focus { pane_id } => Request::PaneFocus(PaneFocusParams {
            pane_id: pane_id.clone(),
            idempotency_key: key(),
        }),
        Command::ClosePane { pane_id } => Request::PaneClose(PaneCloseParams {
            pane_id: pane_id.clone(),
            idempotency_key: key(),
        }),
        Command::Prompt {
            pane_id,
            text,
            attachments,
            ..
        } => Request::PanePrompt(PanePromptParams {
            pane_id: pane_id.clone(),
            text: text.clone(),
            origin: Some(PromptOrigin::Human),
            attachments: (!attachments.is_empty())
                .then(|| attachments.iter().map(|draft| draft.wire().0).collect()),
            idempotency_key: key(),
        }),
        Command::Cancel { pane_id } => Request::PaneCancel(PaneCancelParams {
            pane_id: pane_id.clone(),
            idempotency_key: key(),
        }),
        Command::LoadTranscript { pane_id, .. } => transcript_page(pane_id, None),
        Command::LoadOlder {
            pane_id, before, ..
        } => transcript_page(pane_id, Some(before)),
        Command::LoadCommands { pane_id } => Request::PaneCommandsList(PaneCommandsListParams {
            pane_id: pane_id.clone(),
        }),
        Command::LoadUsage => Request::UsageList(UsageListParams {}),
        Command::LoadAvatars => Request::AvatarList(AvatarListParams {}),
        Command::SetConfig {
            pane_id,
            config_id,
            value,
        } => Request::PaneConfigSet(PaneConfigSetParams {
            pane_id: pane_id.clone(),
            config_id: config_id.clone(),
            value: ConfigValue::V0(value.clone()),
            idempotency_key: key(),
        }),
        Command::SwitchHarness {
            pane_id,
            harness,
            acknowledged,
            model,
            effort,
        } => Request::PaneHarnessSwitch(PaneHarnessSwitchParams {
            pane_id: pane_id.clone(),
            harness: harness.clone(),
            model: model.clone(),
            effort: effort.clone(),
            acknowledged_package: acknowledged.clone(),
            idempotency_key: key(),
        }),
        Command::AnswerPermission {
            pane_id,
            request_id,
            option_id,
        } => Request::PanePermissionAnswer(PanePermissionAnswerParams {
            pane_id: pane_id.clone(),
            request_id: request_id.clone(),
            option_id: option_id.clone(),
            idempotency_key: key(),
        }),
        Command::RenamePane { pane_id, name } => Request::PaneRename(PaneRenameParams {
            pane_id: pane_id.clone(),
            name: name.clone(),
            idempotency_key: key(),
        }),
        _ => return opening(command),
    })
}

/// The request that opens a terminal or an agent.
fn opening(command: &Command) -> Option<Request> {
    Some(match command {
        Command::CreateTerminal {
            workspace_id,
            harness,
            cwd,
            size,
            ..
        } => create(
            workspace_id,
            PaneMode::Terminal,
            // The terminal runs the person's own program: there is no package to acknowledge.
            harness.as_ref().map(|harness| (harness, None)),
            cwd.as_ref(),
            *size,
        ),
        Command::CreateAgent {
            workspace_id,
            harness,
            acknowledged,
            cwd,
            ..
        } => create(
            workspace_id,
            PaneMode::Agent,
            Some((harness, acknowledged.as_ref())),
            cwd.as_ref(),
            None,
        ),
        // Input is sent in pieces by the caller, and the queue comes in pages: the engine fetches
        // them one after the other.
        _ => return None,
    })
}

fn transcript_page(pane_id: &str, before: Option<&String>) -> Request {
    Request::PaneTranscript(PaneTranscriptParams {
        pane_id: pane_id.to_owned(),
        before: before.cloned(),
        limit: Some(client_policy::PAGE_SIZE_TRANSCRIPT),
    })
}

fn create(
    workspace_id: &str,
    mode: PaneMode,
    harness: Option<(&String, Option<&String>)>,
    cwd: Option<&String>,
    size: Option<(u16, u16)>,
) -> Request {
    Request::PaneCreate(PaneCreateParams {
        workspace_id: workspace_id.to_owned(),
        mode,
        cwd: cwd.cloned(),
        name: None,
        cols: size.map(|(_, cols)| u32::from(cols)),
        rows: size.map(|(rows, _)| u32::from(rows)),
        idempotency_key: key(),
        harness: harness.map(|(harness, _)| harness.clone()),
        model: None,
        effort: None,
        permission_mode: None,
        acknowledged_package: harness.and_then(|(_, package)| package.cloned()),
        url: None,
        incognito: None,
        path: None,
        writing_kind: None,
        writing_section: None,
    })
}
