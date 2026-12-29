use super::tests::{open_and_fill_task, sample_task};
use super::*;
use crate::workbench::machines::testing;
use gpui::TestAppContext;
use serde_json::json;
use soyeht_client::Snapshot;
use soyeht_protocol::{Task, Workspace};

fn setup(this: &mut Workbench, cx: &mut Context<Workbench>) {
    let ws = |id: &str| -> Workspace {
        let p = format!("/{id}");
        testing::typed(
            json!({"workspaceId": id, "name": id, "path": p, "order": 0, "layout": null}),
        )
    };
    let task = Task {
        workspace_id: "a".into(),
        state: TaskState::Todo,
        ..sample_task()
    };
    testing::tell(
        this,
        vec![Event::Connected(Snapshot {
            workspaces: vec![ws("a"), ws("b")],
            tasks: vec![serde_json::to_value(task).unwrap()],
            ..Snapshot::default()
        })],
        cx,
    );
}

/// The window with the detail of the task open.
fn detail_window(cx: &mut TestAppContext) -> Entity<Workbench> {
    let window = testing::window(cx, false);
    window.update(cx, |this, cx| {
        setup(this, cx);
        this.open_tasks(cx);
        this.open_task("a", "WS-1", cx);
    });
    window
}

/// The ticket of the comment sent last.
fn last_comment(this: &Workbench) -> u64 {
    let sent = this.sent.last();
    let Some(Command::CommentTask { ticket, .. }) = sent else {
        panic!("a comment was expected, not {sent:?}");
    };
    *ticket
}

#[gpui::test]
fn late_answer_keeps_focus_and_submitting_form_survives_switch(cx: &mut TestAppContext) {
    testing::window(cx, false).update(cx, |this, cx| {
        setup(this, cx);
        this.open_tasks(cx);
        open_and_fill_task(this, cx);
        this.submit_new_task(false, cx);
        let t1 = this.tasks_ui.form.as_ref().unwrap().submitting.unwrap();
        this.select_workspace("b", cx);
        this.open_new_task(cx);
        testing::tell(
            this,
            vec![
                Event::OpenFailed { ticket: t1 },
                Event::Problem {
                    cause: "bad".into(),
                    message: "Denied".into(),
                },
            ],
            cx,
        );
        this.select_workspace("a", cx);
        this.open_new_task(cx);
        let form = this.tasks_ui.form.as_ref().unwrap();
        assert_eq!(
            (
                form.submitting,
                form.error.as_deref(),
                form.title.read(cx).draft().text()
            ),
            (None, Some("Denied"), "Fix")
        );
        this.submit_new_task(false, cx);
        let t2 = this.tasks_ui.form.as_ref().unwrap().submitting.unwrap();
        this.select_destination(Destination::Editor, cx);
        let handle = cx.focus_handle();
        this.field_request = Some(handle.clone());
        testing::tell(
            this,
            vec![Event::TaskPane {
                task: sample_task(),
                ticket: t2,
                pane_id: None,
            }],
            cx,
        );
        assert!(this.tasks_ui.form.is_none() && this.field_request == Some(handle));
    });
}

#[gpui::test]
fn task_form_workspace_verify_comment_and_in_flight_guards(cx: &mut TestAppContext) {
    testing::window(cx, false).update(cx, |this, cx| {
        setup(this, cx);
        this.open_task("a", "WS-1", cx);
        (this.tasks_ui.attention, this.tasks_ui.dispatch_menu) = (true, true);
        open_and_fill_task(this, cx);
        let how = this.tasks_ui.form.as_ref().unwrap().how_to_verify.clone();
        how.update(cx, |f, cx| f.replace("Run tests", cx));
        this.select_workspace("b", cx);
        assert!(this.tasks_ui.selected.is_none() && !this.tasks_ui.attention);
        assert!(!this.tasks_ui.dispatch_menu);
        testing::tell(this, vec![Event::Disconnected("offline".into())], cx);
        let before = this.sent.len();
        this.submit_new_task(false, cx);
        assert_eq!(this.sent.len(), before);
        setup(this, cx);
        this.select_workspace("b", cx);
        this.submit_new_task(false, cx);
        let Some(Command::CreateTask { task, ticket }) = this.sent.last().cloned() else {
            panic!("expected CreateTask");
        };
        assert_eq!(task.workspace_id, "a");
        assert_eq!(task.how_to_verify.as_deref(), Some("Run tests"));
        let err = Event::Problem {
            cause: "refused".into(),
            message: "Bad task".into(),
        };
        testing::tell(this, vec![Event::OpenFailed { ticket }, err], cx);
        assert_eq!(
            this.tasks_ui.form.as_ref().unwrap().error.as_deref(),
            Some("Bad task")
        );

        this.select_workspace("a", cx);
        this.open_task("a", "WS-1", cx);
        let n = this.sent.len();
        this.submit_task_comment(cx);
        assert_eq!(this.sent.len(), n);
        let field = this.tasks_ui.open_comment().unwrap().field.clone();
        field.update(cx, |f, cx| f.replace("Note", cx));
        this.submit_task_comment(cx);
        let ticket = last_comment(this);
        let n = this.sent.len();
        this.submit_task_comment(cx);
        assert_eq!(this.sent.len(), n);
        testing::tell(this, vec![Event::OpenFailed { ticket }], cx);
        // What was typed stays, whatever is shown in between.
        this.select_workspace("b", cx);
        this.select_workspace("a", cx);
        this.open_task("a", "WS-1", cx);
        assert_eq!(field.read(cx).draft().text(), "Note");
        this.submit_task_comment(cx);
        let t2 = last_comment(this);
        testing::tell(this, vec![Event::TaskCommented { ticket: t2 }], cx);
        assert!(field.read(cx).draft().text().is_empty());
        field.update(cx, |f, cx| f.replace("One", cx));
        this.submit_task_comment(cx);
        let ticket = last_comment(this);
        field.update(cx, |f, cx| f.replace("One more", cx));
        testing::tell(this, vec![Event::TaskCommented { ticket }], cx);
        assert!(!field.read(cx).draft().text().is_empty(), "typed since");

        this.dispatch_task("a", "WS-1", cx);
        let d1 = this.sent.len();
        this.dispatch_task("a", "WS-1", cx);
        assert_eq!(this.sent.len(), d1);
        testing::tell(this, vec![Event::Disconnected("lost".into())], cx);
        setup(this, cx);
        let d2 = this.sent.len();
        this.dispatch_task("a", "WS-1", cx);
        assert_eq!(this.sent.len(), d2 + 1);
        this.move_task("a", "WS-1", TaskState::Cancelled, cx);
        let m1 = this.sent.len();
        this.move_task("a", "WS-1", TaskState::Cancelled, cx);
        assert_eq!(this.sent.len(), m1);
        let fail = Event::TaskMoveFailed {
            workspace_id: "a".into(),
            task_id: "WS-1".into(),
        };
        testing::tell(this, vec![fail], cx);
        this.move_task("a", "WS-1", TaskState::Cancelled, cx);
        assert_eq!(this.sent.len(), m1 + 1);
    });
}

/// Goes to the next Tab stop and presses Return there.
fn tab_and_return(window: &mut gpui::VisualTestContext) {
    window.simulate_keystrokes("tab enter");
    window.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    window.run_until_parked();
}

#[gpui::test]
fn the_keyboard_opens_a_task_and_the_menu_of_its_state(cx: &mut TestAppContext) {
    let workbench = testing::window(cx, false);
    workbench.update(cx, |this, cx| {
        setup(this, cx);
        this.open_tasks(cx);
    });
    let window = testing::draw(cx, &workbench);
    tab_and_return(window);
    assert!(workbench.read_with(window, |this, _| this.tasks_ui.selected.is_some()));
    tab_and_return(window);
    assert!(workbench.read_with(window, |this, _| this.tasks_ui.state_menu));
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(workbench.read_with(window, |this, _| {
        !this.tasks_ui.state_menu && this.tasks_ui.selected.is_some()
    }));
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(workbench.read_with(window, |this, _| this.tasks_ui.selected.is_none()));
}

#[gpui::test]
fn task_detail_shows_pending_status_until_detail_arrives(cx: &mut TestAppContext) {
    let wb = detail_window(cx);
    let window = testing::draw(cx, &wb);
    assert!(window.debug_bounds("task-detail-pending").is_some());
    assert!(window.debug_bounds("task-subitems").is_none());
    assert!(window.debug_bounds("task-reviewer-findings").is_none());
    wb.update(window, |this, cx| {
        let task = this.state.task("a", "WS-1").unwrap().clone();
        let detail = testing::typed(json!({
            "task": task, "subitems": [], "comments": [], "attempts": [], "history": []
        }));
        testing::tell(
            this,
            vec![Event::Task(TaskUpdate::Detail(Box::new(detail)))],
            cx,
        );
    });
    window.run_until_parked();
    assert!(window.debug_bounds("task-detail-pending").is_none());
    assert!(window.debug_bounds("task-subitems").is_some());
    assert!(window.debug_bounds("task-reviewer-findings").is_some());
}

#[gpui::test]
fn a_blocked_task_is_unblocked_from_its_detail_once(cx: &mut TestAppContext) {
    let wb = detail_window(cx);
    wb.update(cx, |this, cx| {
        let mut blocked = this.state.task("a", "WS-1").unwrap().clone();
        blocked.blocking = Some(testing::typed(
            json!({"kind": "dependency", "reason": "waits for WS-2"}),
        ));
        testing::tell(this, vec![Event::Task(TaskUpdate::Changed(blocked))], cx);
    });
    let window = testing::draw(cx, &wb);
    let button = window.debug_bounds("task-detail-unblock").unwrap();
    for _ in 0..2 {
        window.simulate_click(button.center(), gpui::Modifiers::default());
        window.run_until_parked();
    }
    let unblocks = |command: &&Command| matches!(command, Command::UnblockTask { task_id, .. } if task_id == "WS-1");
    let sent = wb.read_with(window, |this, _| this.sent.iter().filter(unblocks).count());
    assert_eq!(sent, 1);
}
