//! The workspace's tasks surface: which view is shown, which task is open, the new-task form, and
//! what the person's clicks ask of the engine. What the surface says comes from
//! `soyeht_client::tasks`.

use crate::{
    composer_field::{ComposerEvent, ComposerField, new_form_field},
    destination::Destination,
    workbench::Workbench,
};
use gpui::{Context, Entity, Window, actions};
use soyeht_client::{
    Command, Event,
    commands::NewTask,
    tasks::{self, PRIORITIES},
};
use soyeht_protocol::{TaskExecutor, TaskPriority, TaskState, client_policy};
use std::collections::BTreeSet;

actions!(soyeht, [CreateTask, CreateAndDispatchTask]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TaskView {
    #[default]
    Board,
    List,
}

/// The option of the new-task form whose choices are listed under the options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NewChoice {
    Runner,
    Priority,
    Worktree,
    Dependencies,
}

/// A task being written: what the person has typed and chosen, until it is created.
pub(crate) struct NewTaskForm {
    pub title: Entity<ComposerField>,
    pub description: Entity<ComposerField>,
    pub must_not_change: Entity<ComposerField>,
    pub priority: TaskPriority,
    pub create_worktree: bool,
    /// Run it with the workspace's default agent, else with `harness`.
    pub workspace_default: bool,
    pub harness: Option<String>,
    pub dependencies: BTreeSet<String>,
    pub choice: Option<NewChoice>,
    pub submitting: Option<u64>,
}

#[derive(Default)]
pub(crate) struct TasksUi {
    pub view: TaskView,
    /// The task whose detail is open: its workspace and its id.
    pub selected: Option<(String, String)>,
    pub form: Option<NewTaskForm>,
    /// The list of what needs the person is open.
    pub attention: bool,
    /// The Dispatch list is open.
    pub dispatch_menu: bool,
}

impl TasksUi {
    /// Updates the new-task form for `event`; returns `true` when it closed the form.
    pub(crate) fn answered(&mut self, event: &Event) -> bool {
        match event {
            Event::TaskPane { ticket, .. }
                if self
                    .form
                    .as_ref()
                    .is_some_and(|form| form.submitting == Some(*ticket)) =>
            {
                self.form = None;
                true
            }
            Event::OpenFailed { ticket } => {
                if let Some(form) = self.form.as_mut() {
                    form.submitting.take_if(|sent| sent == ticket);
                }
                false
            }
            _ => false,
        }
    }
}

impl Workbench {
    /// The workspace the tasks surface shows: the selected one.
    pub(crate) fn tasks_workspace(&self) -> Option<String> {
        self.state.selected_workspace_id()
    }

    /// Opens the tasks surface for the selected workspace and reads its tasks again.
    pub(crate) fn open_tasks(&mut self, cx: &mut Context<Self>) {
        self.select_destination(Destination::Tasks, cx);
    }

    /// Reads the workspace's tasks when the surface is shown, as the Mac does.
    pub(crate) fn refresh_tasks(&mut self) {
        if let Some(workspace_id) = self.tasks_workspace() {
            self.send(Command::LoadTasks { workspace_id });
        }
    }

    pub(crate) fn set_task_view(&mut self, view: TaskView, cx: &mut Context<Self>) {
        self.tasks_ui.view = view;
        cx.notify();
    }

    pub(crate) fn open_task(&mut self, workspace_id: &str, task_id: &str, cx: &mut Context<Self>) {
        if self.state.task(workspace_id, task_id).is_some() {
            self.send(Command::LoadTask {
                workspace_id: workspace_id.to_owned(),
                task_id: task_id.to_owned(),
            });
            self.tasks_ui.selected = Some((workspace_id.to_owned(), task_id.to_owned()));
            cx.notify();
        }
    }

    pub(crate) fn close_task(&mut self, cx: &mut Context<Self>) {
        self.tasks_ui.selected = None;
        cx.notify();
    }

    pub(crate) fn toggle_attention(&mut self, cx: &mut Context<Self>) {
        self.tasks_ui.attention = !self.tasks_ui.attention;
        self.tasks_ui.dispatch_menu = false;
        cx.notify();
    }

    pub(crate) fn toggle_dispatch_menu(&mut self, cx: &mut Context<Self>) {
        self.tasks_ui.dispatch_menu = !self.tasks_ui.dispatch_menu;
        self.tasks_ui.attention = false;
        cx.notify();
    }

    /// A card was dropped on a column: the task moves there.
    pub(crate) fn move_task(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        state: TaskState,
        cx: &mut Context<Self>,
    ) {
        let moves = self
            .state
            .task(workspace_id, task_id)
            .is_some_and(|task| task.state != state);
        if !moves {
            return;
        }
        self.send(Command::MoveTask {
            workspace_id: workspace_id.to_owned(),
            task_id: task_id.to_owned(),
            state,
            reason: client_policy::TASK_MOVE_REASON.to_owned(),
        });
        cx.notify();
    }

    /// Hands a task to an agent in a new pane, which takes the keyboard when it arrives.
    pub(crate) fn dispatch_task(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self.state.task(workspace_id, task_id) else {
            return;
        };
        let (workspace_id, preset) = (
            task.workspace_id.clone(),
            task.executor.clone().unwrap_or(TaskExecutor {
                workspace_default: true,
                harness: None,
                model: None,
                effort: None,
                permission_mode: None,
            }),
        );
        let ticket = self.next_ticket();
        self.state.expect_open(ticket, &workspace_id);
        let taken = self.send(Command::DispatchTask {
            workspace_id,
            task_id: task_id.to_owned(),
            preset,
            ticket,
        });
        if !taken {
            self.state
                .apply(soyeht_client::Event::OpenFailed { ticket });
        }
        self.tasks_ui.dispatch_menu = false;
        cx.notify();
    }

    pub(crate) fn open_new_task(&mut self, cx: &mut Context<Self>) {
        let palette = self.theme.palette();
        let field = |cx: &mut Context<Self>| {
            let field = new_form_field(palette, cx);
            cx.subscribe(
                &field,
                |this, field, event: &ComposerEvent, cx| match event {
                    // Return adds a line in the text areas and creates nothing by itself.
                    ComposerEvent::Submit => field.update(cx, |field, cx| field.insert("\n", cx)),
                    ComposerEvent::Dismiss => this.close_new_task(cx),
                    ComposerEvent::Attach => {}
                },
            )
            .detach();
            field
        };
        let form = NewTaskForm {
            title: field(cx),
            description: field(cx),
            must_not_change: field(cx),
            priority: TaskPriority::Medium,
            create_worktree: true,
            workspace_default: true,
            harness: None,
            dependencies: BTreeSet::new(),
            choice: None,
            submitting: None,
        };
        self.focus_field_when_drawn(&form.title, cx);
        self.tasks_ui.form = Some(form);
        cx.notify();
    }

    pub(crate) fn close_new_task(&mut self, cx: &mut Context<Self>) {
        self.tasks_ui.form = None;
        self.field_request = None;
        cx.notify();
    }

    pub(crate) fn edit_new_task(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut NewTaskForm),
    ) {
        if let Some(form) = self.tasks_ui.form.as_mut() {
            change(form);
            cx.notify();
        }
    }

    /// The text of the form's fields: the title, the description and what must not change.
    pub(crate) fn new_task_text(&self, cx: &mut Context<Self>) -> Option<[String; 3]> {
        let form = self.tasks_ui.form.as_ref()?;
        let read = |field: &Entity<ComposerField>, cx: &mut Context<Self>| {
            field.read(cx).draft().text().to_owned()
        };
        Some([
            read(&form.title, cx),
            read(&form.description, cx),
            read(&form.must_not_change, cx),
        ])
    }

    /// The keys of the form's two buttons (`shortcuts::CREATE_TASK`): with no form open the key
    /// is not the form's.
    pub(crate) fn create_task_key(
        &mut self,
        _: &CreateTask,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The same keys answer the folder picker, which is over whatever form is open.
        if self.folder_choice.is_some() {
            crate::folder_flow::choose(self, cx);
            return;
        }
        self.new_task_key(false, cx);
    }

    pub(crate) fn create_and_dispatch_task_key(
        &mut self,
        _: &CreateAndDispatchTask,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_task_key(true, cx);
    }

    fn new_task_key(&mut self, dispatch: bool, cx: &mut Context<Self>) {
        if self.sheet_is_modal() {
            return;
        }
        if self.tasks_ui.form.is_some() {
            self.submit_new_task(dispatch, cx);
        } else {
            cx.propagate();
        }
    }

    /// Creates the task, and dispatches it when asked, once the required fields are filled.
    pub(crate) fn submit_new_task(&mut self, dispatch: bool, cx: &mut Context<Self>) {
        let Some([title, description, must_not_change]) = self.new_task_text(cx) else {
            return;
        };
        let Some(workspace_id) = self.tasks_workspace() else {
            return;
        };
        let Some(form) = self.tasks_ui.form.as_ref() else {
            return;
        };
        let missing = tasks::missing_required_fields(&title, &description, &must_not_change);
        if form.submitting.is_some()
            || !missing.is_empty()
            || (!form.workspace_default && form.harness.is_none())
        {
            return;
        }
        let executor = TaskExecutor {
            workspace_default: form.workspace_default,
            harness: form.harness.clone().filter(|_| !form.workspace_default),
            model: None,
            effort: None,
            permission_mode: None,
        };
        let task = NewTask {
            workspace_id: workspace_id.clone(),
            title,
            description,
            how_to_verify: None,
            must_not_change,
            executor: Some(executor),
            priority: form.priority.clone(),
            create_worktree: form.create_worktree,
            dependencies: form.dependencies.iter().cloned().collect(),
            dispatch,
            race_id: None,
        };
        let ticket = self.next_ticket();
        if dispatch {
            self.state.expect_open(ticket, &workspace_id);
        }
        if self.send(Command::CreateTask {
            task: Box::new(task),
            ticket,
        }) {
            if let Some(form) = self.tasks_ui.form.as_mut() {
                form.submitting = Some(ticket);
            }
        } else {
            self.state
                .apply(soyeht_client::Event::OpenFailed { ticket });
        }
        cx.notify();
    }

    pub(crate) fn priorities() -> &'static [TaskPriority] {
        &PRIORITIES
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::workbench::machines::{self, testing};
    use gpui::TestAppContext;
    use serde_json::json;
    use soyeht_client::machines::MachineId;
    use soyeht_protocol::Task;

    fn sample_task() -> Task {
        testing::typed(json!({
            "taskId": "WS-1",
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

    fn open_and_fill_task(this: &mut Workbench, cx: &mut Context<Workbench>) {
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
    fn a_parked_machines_new_task_form_is_unlocked_and_closed_by_its_answers(
        cx: &mut TestAppContext,
    ) {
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
}
