use super::*;
use crate::workbench::machines::{self, testing};
use gpui::TestAppContext;
use serde_json::json;
use soyeht_client::machines::MachineId;
use soyeht_protocol::Task;

pub(super) fn sample_task() -> Task {
    task_with_id("WS-1")
}

fn task_with_id(id: &str) -> Task {
    testing::typed(json!({
        "taskId": id,
        "workspaceId": "w",
        "title": "Fix",
        "description": "Keep this",
        "mustNotChange": "Tests",
        "state": TaskState::InReview,
        "priority": TaskPriority::Medium,
        "dependencies": [],
        "currentAttempt": 0,
        "prContract": false,
        "createdAt": "2026-12-25T00:00:00Z",
        "createdBy": "you", "version": 1, "phrase": "",
    }))
}

fn open_sample_task(this: &mut Workbench, cx: &mut Context<Workbench>) {
    let task = Event::Task(TaskUpdate::Changed(sample_task()));
    testing::tell(this, vec![task], cx);
    this.open_task("w", "WS-1", cx);
}

pub(crate) fn open_and_fill_task(this: &mut Workbench, cx: &mut Context<Workbench>) {
    this.open_new_task(cx);
    let form = this.tasks_ui.form.as_ref().unwrap();
    let typed = [
        (form.title.clone(), "Fix"),
        (form.description.clone(), "Keep this"),
        (form.must_not_change.clone(), "Tests"),
    ];
    for (field, text) in typed {
        field.update(cx, |field, cx| field.replace(text, cx));
    }
}

pub(crate) fn assert_ticketed_form(
    cx: &mut TestAppContext,
    open_and_fill: impl FnOnce(&mut Workbench, &mut Context<Workbench>),
    submit: impl Fn(&mut Workbench, &mut Context<Workbench>),
    submitting: impl Fn(&Workbench) -> Option<Option<u64>>,
    assert_text: impl Fn(&Workbench, &Context<Workbench>),
    succeeded: impl Fn(u64) -> Event,
) {
    testing::window(cx, false).update(cx, |this, cx| {
        open_and_fill(this, cx);
        submit(this, cx);
        let ticket = submitting(this).unwrap().unwrap();
        let sent = this.sent.len();
        submit(this, cx);
        assert_eq!(this.sent.len(), sent);

        testing::tell(
            this,
            vec![
                Event::OpenFailed { ticket: ticket + 1 },
                succeeded(ticket + 1),
            ],
            cx,
        );
        assert_eq!(submitting(this), Some(Some(ticket)));

        testing::tell(
            this,
            vec![
                Event::OpenFailed { ticket },
                Event::Problem {
                    cause: "invalid_request".into(),
                    message: "Refused".into(),
                },
            ],
            cx,
        );
        assert_eq!(submitting(this), Some(None));
        assert_text(this, cx);
        assert_eq!(this.state.problem(), Some("Refused"));

        submit(this, cx);
        let second = submitting(this).unwrap().unwrap();
        assert_ne!(second, ticket);
        testing::tell(this, vec![succeeded(second)], cx);
        assert_eq!(submitting(this), None);
    });
}

#[gpui::test]
fn the_new_task_form_keeps_its_text_after_a_refusal_and_closes_after_task_pane(
    cx: &mut TestAppContext,
) {
    let task = sample_task();
    assert_ticketed_form(
        cx,
        open_and_fill_task,
        |this, cx| this.submit_new_task(false, cx),
        |this| this.tasks_ui.form.as_ref().map(|form| form.submitting),
        |this, cx| {
            let form = this.tasks_ui.form.as_ref().unwrap();
            assert_eq!(form.title.read(cx).draft().text(), "Fix");
            assert_eq!(form.description.read(cx).draft().text(), "Keep this");
            assert_eq!(form.must_not_change.read(cx).draft().text(), "Tests");
        },
        move |ticket| Event::TaskPane {
            task: task.clone(),
            ticket,
            pane_id: None,
        },
    );
}

#[gpui::test]
fn a_parked_machines_new_task_form_is_unlocked_and_closed_by_its_answers(cx: &mut TestAppContext) {
    let task = sample_task();
    testing::window(cx, false).update(cx, |this, cx| {
        open_and_fill_task(this, cx);
        let other = this.machines.rows(None)[1].id.clone();
        let answers: [&dyn Fn(u64) -> Event; 2] =
            [&|ticket| Event::OpenFailed { ticket }, &|ticket| {
                Event::TaskPane {
                    task: task.clone(),
                    ticket,
                    pane_id: None,
                }
            }];
        let mut after = Vec::new();
        for answer in answers {
            this.submit_new_task(false, cx);
            let ticket = this.tasks_ui.form.as_ref().unwrap().submitting.unwrap();
            machines::switch(this, &other, cx);
            testing::tell_local(this, vec![answer(ticket)], cx);
            machines::switch(this, &MachineId::local(), cx);
            after.push(this.tasks_ui.form.as_ref().map(|form| form.submitting));
        }
        assert_eq!(after, [Some(None), None], "unlocked, then closed");
    });
}

#[gpui::test]
fn idle_comment_fields_are_dropped_on_leave_and_all_on_workspace_close(cx: &mut TestAppContext) {
    testing::window(cx, false).update(cx, |this, cx| {
        let tasks = ["WS-1", "WS-2"]
            .map(|id| Event::Task(TaskUpdate::Changed(task_with_id(id))))
            .to_vec();
        testing::tell(this, tasks, cx);
        this.open_task("w", "WS-1", cx);
        this.close_task(cx);
        assert!(this.tasks_ui.comments.is_empty());
        this.open_task("w", "WS-1", cx);
        let field = this.tasks_ui.open_comment().unwrap().field.clone();
        field.update(cx, |field, cx| field.replace("keep me", cx));
        this.open_task("w", "WS-2", cx);
        this.close_task(cx);
        assert_eq!(this.tasks_ui.comments.len(), 1);
        this.open_task("w", "WS-1", cx);
        let kept = &this.tasks_ui.open_comment().unwrap().field;
        assert_eq!(kept.read(cx).draft().text(), "keep me");
        let closed = Event::Notification {
            name: EventName::WorkspaceClosed,
            params: json!({"eventId": "1", "at": "now", "workspaceId": "w"}),
        };
        testing::tell(this, vec![closed], cx);
        assert!(this.tasks_ui.comments.is_empty());
    });
}

#[gpui::test]
fn without_a_connection_a_comment_and_a_new_task_say_so_and_keep_the_text(cx: &mut TestAppContext) {
    testing::window(cx, false).update(cx, |this, cx| {
        open_sample_task(this, cx);
        let comment = this.tasks_ui.open_comment().unwrap().field.clone();
        comment.update(cx, |field, cx| field.replace("keep me", cx));
        testing::tell(this, vec![Event::Disconnected("lost".into())], cx);
        this.state.dismiss_problem();
        this.submit_task_comment(cx);
        assert!(this.state.problem().is_some());
        assert_eq!(comment.read(cx).draft().text(), "keep me");
        this.state.dismiss_problem();
        open_and_fill_task(this, cx);
        this.submit_new_task(false, cx);
        assert!(this.state.problem().is_some() && this.tasks_ui.form.is_some());
    });
}

#[gpui::test]
fn a_new_connection_reads_the_open_task_again(cx: &mut TestAppContext) {
    testing::window(cx, false).update(cx, |this, cx| {
        open_sample_task(this, cx);
        this.sent.clear();
        let snapshot = soyeht_client::Snapshot {
            workspaces: this.state.workspaces().to_vec(),
            tasks: vec![serde_json::to_value(sample_task()).unwrap()],
            ..soyeht_client::Snapshot::default()
        };
        testing::tell(this, vec![Event::Connected(snapshot)], cx);
        let read = |command: &Command| {
            matches!(command, Command::LoadTask { workspace_id, task_id }
                if workspace_id == "w" && task_id == "WS-1")
        };
        assert_eq!(this.sent.iter().filter(|sent| read(sent)).count(), 1);
    });
}

#[gpui::test]
fn a_workspace_or_task_that_goes_gives_the_keys_back(cx: &mut TestAppContext) {
    testing::window(cx, false).update(cx, |this, cx| {
        open_and_fill_task(this, cx);
        let closed = crate::rename::tests::closed_elsewhere(EventName::WorkspaceClosed);
        assert!(this.tasks_ui.answered(&closed[0]));

        for id in ["WS-1", "WS-2"] {
            let task = Event::Task(TaskUpdate::Changed(task_with_id(id)));
            testing::tell(this, vec![task], cx);
        }
        this.open_task("w", "WS-1", cx);
        let field = this.tasks_ui.open_comment().unwrap().field.clone();
        field.update(cx, |f, cx| f.replace("keep me", cx));
        this.open_task("w", "WS-2", cx);
        // Reconnect with workspace "w" still open, but neither task present.
        testing::tell(
            this,
            vec![Event::Connected(soyeht_client::Snapshot {
                workspaces: this.state.workspaces().to_vec(),
                ..soyeht_client::Snapshot::default()
            })],
            cx,
        );
        assert!(this.tasks_ui.selected.is_none());
        assert!(!this.tasks_ui.comments.is_empty(), "what was typed stays");
    });
}
