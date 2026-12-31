//! The requests of tasks: reading, creating, moving and dispatching them.

use super::{Command, key};
use soyeht_protocol::{
    Request, TaskCommentParams, TaskCreateParams, TaskDispatchParams, TaskMoveParams,
    TaskShowParams, TaskUnblockParams,
};

/// The request a command of a task needs, or `None` when it is not one of these. All the tasks of
/// a workspace come in pages, which the engine fetches one after the other.
pub(super) fn request(command: &Command) -> Option<Request> {
    Some(match command {
        Command::LoadTask {
            workspace_id,
            task_id,
        } => Request::TaskShow(TaskShowParams {
            workspace_id: workspace_id.clone(),
            task_id: task_id.clone(),
        }),
        Command::CreateTask { task, .. } => Request::TaskCreate(TaskCreateParams {
            workspace_id: task.workspace_id.clone(),
            title: task.title.clone(),
            description: Some(task.description.clone()),
            how_to_verify: task.how_to_verify.clone(),
            must_not_change: task.must_not_change.clone(),
            executor: task.executor.clone(),
            priority: Some(task.priority.clone()),
            create_worktree: Some(task.create_worktree),
            permission_mode: None,
            dependencies: Some(task.dependencies.clone()),
            dispatch: Some(task.dispatch),
            race_id: task.race_id.clone(),
            idempotency_key: key(),
        }),
        Command::MoveTask {
            workspace_id,
            task_id,
            state,
            reason,
        } => Request::TaskMove(TaskMoveParams {
            workspace_id: workspace_id.clone(),
            task_id: task_id.clone(),
            state: state.clone(),
            reason: reason.clone(),
            idempotency_key: key(),
        }),
        Command::DispatchTask {
            workspace_id,
            task_id,
            preset,
            ..
        } => Request::TaskDispatch(TaskDispatchParams {
            workspace_id: workspace_id.clone(),
            task_id: task_id.clone(),
            preset: preset.clone(),
            idempotency_key: key(),
        }),
        Command::UnblockTask {
            workspace_id,
            task_id,
        } => Request::TaskUnblock(TaskUnblockParams {
            workspace_id: workspace_id.clone(),
            task_id: task_id.clone(),
            reason: None,
            idempotency_key: key(),
        }),
        Command::CommentTask {
            workspace_id,
            task_id,
            text,
            ..
        } => Request::TaskComment(TaskCommentParams {
            workspace_id: workspace_id.clone(),
            task_id: task_id.clone(),
            text: text.clone(),
            pane_id: None,
            session_generation: None,
            attempt: None,
            idempotency_key: key(),
        }),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{Command, outcome, request};
    use crate::Event;
    use serde_json::{Value, json};
    use soyeht_protocol::method;

    #[test]
    fn comment_task_uses_human_params_and_carries_its_ticket() {
        let comment = Command::CommentTask {
            workspace_id: "w".into(),
            task_id: "WS-1".into(),
            text: "Looks good".into(),
            ticket: 11,
        };
        assert_eq!(comment.ticket(), Some(11));
        assert!(!comment.is_background());
        let sent: Value = serde_json::to_value(request(&comment).unwrap()).unwrap();
        assert_eq!(sent["method"], method::TASK_COMMENT);
        assert_eq!(sent["params"]["text"], "Looks good");
        for absent in ["paneId", "sessionGeneration", "attempt"] {
            assert!(sent["params"].get(absent).is_none(), "{absent}");
        }
        assert!(matches!(
            outcome(&comment, json!({})).unwrap(),
            Some(Event::TaskCommented { ticket: 11 })
        ));
    }

    #[test]
    fn unblocking_sends_no_reason_and_is_answered_as_a_move() {
        let unblock = Command::UnblockTask {
            workspace_id: "w".into(),
            task_id: "WS-1".into(),
        };
        let sent: Value = serde_json::to_value(request(&unblock).unwrap()).unwrap();
        assert_eq!(sent["method"], method::TASK_UNBLOCK);
        assert_eq!(sent["params"]["taskId"], "WS-1");
        assert!(sent["params"].get("reason").is_none());
        assert!(matches!(
            unblock.failure(&crate::Error::Disconnected),
            Some(Event::TaskMoveFailed { task_id, .. }) if task_id == "WS-1"
        ));
    }

    #[test]
    fn a_task_load_failure_command_tells_the_replica() {
        let load = Command::LoadTask {
            workspace_id: "w".into(),
            task_id: "WS-1".into(),
        };
        assert!(matches!(
            load.failure(&crate::Error::Disconnected),
            Some(Event::TaskLoadFailed {
                workspace_id,
                task_id,
                reason,
            }) if workspace_id == "w" && task_id == "WS-1" && !reason.is_empty()
        ));
    }
}
