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
    Command, Connection, Event,
    commands::NewTask,
    tasks::{self, PRIORITIES, TaskUpdate},
};
use soyeht_protocol::{TaskExecutor, TaskPriority, TaskState, client_policy};
use std::collections::{BTreeSet, HashMap};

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

/// Said in the form when the connection ended before the engine answered: the task may be there.
const ANSWER_LOST: &str =
    "The connection was lost before the answer. See whether the task is in the list.";

/// A task being written: what the person has typed and chosen, until it is created.
pub(crate) struct NewTaskForm {
    /// The workspace the form was opened for: the task and its dependencies stay there.
    pub workspace_id: Option<String>,
    pub title: Entity<ComposerField>,
    pub description: Entity<ComposerField>,
    pub how_to_verify: Entity<ComposerField>,
    pub must_not_change: Entity<ComposerField>,
    pub priority: TaskPriority,
    pub create_worktree: bool,
    /// Run it with the workspace's default agent, else with `harness`.
    pub workspace_default: bool,
    pub harness: Option<String>,
    pub dependencies: BTreeSet<String>,
    pub choice: Option<NewChoice>,
    pub submitting: Option<u64>,
    pub error: Option<String>,
    awaiting_error: bool,
}

/// The comment line of a task.
pub(crate) struct CommentDraft {
    pub field: Entity<ComposerField>,
    pub sending: Option<u64>,
    /// The text being sent.
    sent: String,
    /// The engine accepted `sent`, and the field has not been told yet.
    accepted: bool,
}

#[derive(Default)]
pub(crate) struct TasksUi {
    pub view: TaskView,
    /// The task whose detail is open: its workspace and its id.
    pub selected: Option<(String, String)>,
    /// The state-move menu in the open detail is open.
    pub state_menu: bool,
    /// The comment being written on each task, by workspace and id. It stays while the detail is
    /// closed, so what was typed is there when the task is opened again.
    comments: HashMap<(String, String), CommentDraft>,
    pub form: Option<NewTaskForm>,
    /// The list of what needs the person is open.
    pub attention: bool,
    /// The Dispatch list is open.
    pub dispatch_menu: bool,
    /// Tasks with a move request currently in flight.
    moving: BTreeSet<(String, String)>,
    /// Dispatch requests currently in flight, keyed by ticket.
    dispatching: HashMap<u64, (String, String)>,
}

/// What is typed in `field` without the space around it, or none when that is nothing.
fn typed(field: &Entity<ComposerField>, cx: &Context<Workbench>) -> Option<String> {
    let text = field.read(cx).draft().text().trim().to_owned();
    (!text.is_empty()).then_some(text)
}

impl TasksUi {
    pub(crate) fn is_moving(&self, workspace_id: &str, task_id: &str) -> bool {
        self.moving
            .contains(&(workspace_id.to_owned(), task_id.to_owned()))
    }

    pub(crate) fn is_dispatching(&self, workspace_id: &str, task_id: &str) -> bool {
        self.dispatching
            .values()
            .any(|(workspace, id)| workspace == workspace_id && id == task_id)
    }

    /// Closes workspace-scoped detail and popovers when another workspace is selected,
    /// leaving any open new-task form intact.
    pub(crate) fn workspace_changed(&mut self) {
        self.selected = None;
        self.state_menu = false;
        self.attention = false;
        self.dispatch_menu = false;
    }

    /// The comment line of the open detail.
    pub(crate) fn open_comment(&self) -> Option<&CommentDraft> {
        self.comments.get(self.selected.as_ref()?)
    }

    /// Updates task UI state for `event`; returns `true` when it closed the new-task form.
    pub(crate) fn answered(&mut self, event: &Event) -> bool {
        match event {
            Event::TaskPane { ticket, .. } => {
                self.dispatching.remove(ticket);
                if self
                    .form
                    .as_ref()
                    .is_some_and(|form| form.submitting == Some(*ticket))
                {
                    self.form = None;
                    return true;
                }
                false
            }
            Event::OpenFailed { ticket } => {
                self.dispatching.remove(ticket);
                if let Some(form) = self.form.as_mut()
                    && form.submitting.take_if(|sent| sent == ticket).is_some()
                {
                    form.awaiting_error = true;
                }
                for comment in self.comments.values_mut() {
                    comment.sending.take_if(|sent| sent == ticket);
                }
                false
            }
            Event::Problem { message, .. } => {
                if let Some(form) = self.form.as_mut()
                    && form.awaiting_error
                {
                    form.awaiting_error = false;
                    form.error = Some(message.clone());
                }
                false
            }
            Event::TaskCommented { ticket } => {
                for comment in self.comments.values_mut() {
                    comment.accepted |= comment.sending.take_if(|sent| sent == ticket).is_some();
                }
                false
            }
            Event::Task(TaskUpdate::Moved(task)) => {
                self.moving
                    .remove(&(task.workspace_id.clone(), task.task_id.clone()));
                false
            }
            Event::TaskMoveFailed {
                workspace_id,
                task_id,
            } => {
                self.moving.remove(&(workspace_id.clone(), task_id.clone()));
                false
            }
            Event::Disconnected(_) | Event::Connected(_) => {
                self.moving.clear();
                self.dispatching.clear();
                if let Some(form) = self.form.as_mut() {
                    let was_submitting = form.submitting.take().is_some();
                    form.awaiting_error = false;
                    if was_submitting {
                        form.error = Some(ANSWER_LOST.to_owned());
                    }
                }
                for comment in self.comments.values_mut() {
                    comment.sending = None;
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
            let key = (workspace_id.to_owned(), task_id.to_owned());
            if self.tasks_ui.selected.as_ref() != Some(&key) {
                if !self.tasks_ui.comments.contains_key(&key) {
                    let draft = self.new_comment_draft(cx);
                    self.tasks_ui.comments.insert(key.clone(), draft);
                }
                self.tasks_ui.selected = Some(key);
                self.tasks_ui.state_menu = false;
            }
            cx.notify();
        }
    }

    fn new_comment_draft(&self, cx: &mut Context<Self>) -> CommentDraft {
        let palette = self.theme.palette();
        let field = new_form_field(palette, cx);
        field.update(cx, |field, _| field.style(palette, "Comment\u{2026}"));
        cx.subscribe(&field, |this, _, event: &ComposerEvent, cx| match event {
            ComposerEvent::Submit => this.submit_task_comment(cx),
            ComposerEvent::Dismiss => {
                if this.tasks_ui.state_menu {
                    this.tasks_ui.state_menu = false;
                    cx.notify();
                } else {
                    this.close_task(cx);
                }
            }
            ComposerEvent::Attach => {}
        })
        .detach();
        CommentDraft {
            field,
            sending: None,
            sent: String::new(),
            accepted: false,
        }
    }

    /// Empties the comment line of a task whose comment the engine accepted, unless the person has
    /// typed in it since.
    pub(crate) fn sync_comment_drafts(&mut self, cx: &mut Context<Self>) {
        for comment in self.tasks_ui.comments.values_mut() {
            if std::mem::take(&mut comment.accepted) {
                comment.field.update(cx, |field, cx| {
                    if field.draft().text().trim() == comment.sent {
                        field.clear(cx);
                    }
                });
            }
        }
    }

    pub(crate) fn submit_task_comment(&mut self, cx: &mut Context<Self>) {
        let (Some(key), Some(comment)) =
            (self.tasks_ui.selected.clone(), self.tasks_ui.open_comment())
        else {
            return;
        };
        let Some(text) = typed(&comment.field, cx) else {
            return;
        };
        if comment.sending.is_some() || self.state.connection != Connection::Connected {
            return;
        }
        let ticket = self.next_ticket();
        if self.send(Command::CommentTask {
            workspace_id: key.0.clone(),
            task_id: key.1.clone(),
            text: text.clone(),
            ticket,
        }) && let Some(comment) = self.tasks_ui.comments.get_mut(&key)
        {
            (comment.sending, comment.sent) = (Some(ticket), text);
        }
        cx.notify();
    }

    pub(crate) fn toggle_task_state_menu(&mut self, cx: &mut Context<Self>) {
        self.tasks_ui.state_menu = !self.tasks_ui.state_menu;
        cx.notify();
    }

    pub(crate) fn close_task(&mut self, cx: &mut Context<Self>) {
        self.tasks_ui.selected = None;
        self.tasks_ui.state_menu = false;
        self.focus_pane_or_window(cx);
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

    /// A card was dropped on a column or chosen from the detail state menu: the task moves there.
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
        if !moves || self.tasks_ui.is_moving(workspace_id, task_id) {
            return;
        }
        if self.send(Command::MoveTask {
            workspace_id: workspace_id.to_owned(),
            task_id: task_id.to_owned(),
            state,
            reason: client_policy::TASK_MOVE_REASON.to_owned(),
        }) {
            self.tasks_ui
                .moving
                .insert((workspace_id.to_owned(), task_id.to_owned()));
        }
        cx.notify();
    }

    /// Hands a task to an agent in a new pane, which takes the keyboard when it arrives.
    pub(crate) fn dispatch_task(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self.tasks_ui.is_dispatching(workspace_id, task_id) {
            return;
        }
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
            workspace_id: workspace_id.clone(),
            task_id: task_id.to_owned(),
            preset,
            ticket,
        });
        if taken {
            self.tasks_ui
                .dispatching
                .insert(ticket, (workspace_id, task_id.to_owned()));
        } else {
            self.state
                .apply(soyeht_client::Event::OpenFailed { ticket });
        }
        self.tasks_ui.dispatch_menu = false;
        cx.notify();
    }

    pub(crate) fn open_new_task(&mut self, cx: &mut Context<Self>) {
        let workspace_id = self.tasks_workspace();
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
            workspace_id,
            title: field(cx),
            description: field(cx),
            how_to_verify: field(cx),
            must_not_change: field(cx),
            priority: TaskPriority::Medium,
            create_worktree: true,
            workspace_default: true,
            harness: None,
            dependencies: BTreeSet::new(),
            choice: None,
            submitting: None,
            error: None,
            awaiting_error: false,
        };
        self.focus_field_when_drawn(&form.title, cx);
        // The detail would be under the form, with its controls still in reach of the Tab key.
        self.tasks_ui.selected = None;
        self.tasks_ui.state_menu = false;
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

    /// Tab goes through the cards or rows of the surface and what is open over it, and Escape closes
    /// what is open, the last opened first.
    pub(crate) fn tasks_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = &event.keystroke.modifiers;
        if self.destination != Destination::Tasks
            || self.sheet_is_modal()
            || self.rename.is_some()
            || self.menus.any_open()
            || modifiers.control
            || modifiers.alt
            || modifiers.platform
        {
            return;
        }
        match event.keystroke.key.as_str() {
            "tab" if modifiers.shift => window.focus_prev(cx),
            "tab" => window.focus_next(cx),
            "escape" if self.tasks_ui.form.is_some() => self.close_new_task(cx),
            "escape" if self.tasks_ui.state_menu => self.toggle_task_state_menu(cx),
            "escape" if self.tasks_ui.selected.is_some() => self.close_task(cx),
            _ => return,
        }
        cx.stop_propagation();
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
        if self.tasks_ui.form.is_some() && self.destination == Destination::Tasks {
            self.submit_new_task(dispatch, cx);
        } else {
            cx.propagate();
        }
    }

    /// Creates the task, and dispatches it when asked, once the required fields are filled.
    pub(crate) fn submit_new_task(&mut self, dispatch: bool, cx: &mut Context<Self>) {
        if self.state.connection != Connection::Connected {
            return;
        }
        let Some([title, description, must_not_change]) = self.new_task_text(cx) else {
            return;
        };
        let Some(form) = self.tasks_ui.form.as_ref() else {
            return;
        };
        let Some(workspace_id) = form.workspace_id.clone() else {
            return;
        };
        let how_to_verify = typed(&form.how_to_verify, cx);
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
            how_to_verify,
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
        if let Some(form) = self.tasks_ui.form.as_mut() {
            form.error = None;
            form.awaiting_error = false;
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
            let reason = self.state.problem().map(str::to_owned);
            if let Some(form) = self.tasks_ui.form.as_mut() {
                form.error = reason;
            }
        }
        cx.notify();
    }

    pub(crate) fn priorities() -> &'static [TaskPriority] {
        &PRIORITIES
    }
}

#[cfg(test)]
mod screen_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::workbench::machines::{self, testing};
    use gpui::TestAppContext;
    use serde_json::json;
    use soyeht_client::machines::MachineId;
    use soyeht_protocol::Task;

    pub(super) fn sample_task() -> Task {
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

    pub(super) fn open_and_fill_task(this: &mut Workbench, cx: &mut Context<Workbench>) {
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
