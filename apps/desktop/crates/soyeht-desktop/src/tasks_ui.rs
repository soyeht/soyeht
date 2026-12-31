//! The workspace's tasks surface: which view is shown, which task is open, the new-task form, and
//! what the person's clicks ask of the engine. What the surface says comes from
//! `soyeht_client::tasks`.

use crate::views::form_fields::untouched;
use crate::{
    composer_field::{ComposerEvent, ComposerField, new_form_field},
    destination::Destination,
    workbench::Workbench,
};
use gpui::{Context, Entity, Subscription, Window, actions};
use soyeht_client::{
    Command, Event,
    commands::NewTask,
    tasks::{self, PRIORITIES, TaskUpdate},
};
use soyeht_protocol::{EventName, TaskExecutor, TaskPriority, TaskState, client_policy};
use std::collections::{BTreeSet, HashMap, HashSet};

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
    pub shown: bool,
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
    /// Dropped with the draft so leaving a task or closing its workspace releases the listener.
    _subscription: Subscription,
}

#[derive(Default)]
pub(crate) struct TasksUi {
    /// The height the tasks card was last drawn at: its popovers fit inside it.
    pub card_height: Option<f32>,
    pub view: TaskView,
    /// The task whose detail is open: its workspace and its id.
    pub selected: Option<(String, String)>,
    /// The state-move menu in the open detail is open.
    pub state_menu: bool,
    /// The comment being written on each task, by workspace and id. It stays while the detail is
    /// closed, so what was typed is there when the task is opened again.
    comments: HashMap<(String, String), CommentDraft>,
    pub form: Option<NewTaskForm>,
    /// What was typed for a new task of the other workspaces.
    put_away: HashMap<Option<String>, NewTaskForm>,
    /// The list of what needs the person is open.
    pub attention: bool,
    /// The Dispatch list is open.
    pub dispatch_menu: bool,
    /// Tasks with a request to move or unblock them currently in flight.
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
    pub(crate) fn form_shown(&self) -> bool {
        self.form.as_ref().is_some_and(|form| form.shown)
    }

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
    pub(crate) fn workspace_changed(&mut self, cx: &Context<Workbench>) {
        self.leave_task(cx);
        self.attention = false;
        self.dispatch_menu = false;
    }

    /// Leaves the open task detail and drops its comment field when empty and idle.
    fn leave_task(&mut self, cx: &Context<Workbench>) {
        if let Some(key) = self.selected.take() {
            self.drop_idle_comment(&key, cx);
        }
        self.state_menu = false;
    }

    /// Drops `key`'s comment field when nothing is typed in it and no send is in flight.
    fn drop_idle_comment(&mut self, key: &(String, String), cx: &Context<Workbench>) {
        let idle = self.comments.get(key).is_some_and(|draft| {
            draft.sending.is_none()
                && !draft.accepted
                && draft.field.read(cx).draft().text().is_empty()
        });
        if idle {
            self.comments.remove(key);
        }
    }

    /// Drops every comment draft, open detail and task draft of a workspace that is not `open`.
    /// Returns `true` when an open task detail or visible new-task form was closed.
    fn keep_workspaces(&mut self, open: impl Fn(&str) -> bool) -> bool {
        self.comments.retain(|(ws, _), _| open(ws));
        let mut closed = false;
        if self.selected.as_ref().is_some_and(|(ws, _)| !open(ws)) {
            self.selected = None;
            self.state_menu = false;
            closed = true;
        }
        let of = |form: &NewTaskForm| form.workspace_id.as_deref().is_none_or(&open);
        if self.form.as_ref().is_some_and(|form| !of(form)) {
            closed |= self.form.take().is_some_and(|form| form.shown);
        }
        self.put_away.retain(|_, form| of(form));
        closed
    }

    /// Brings the form of `workspace` in place of another one's, whose text stays with it.
    pub(crate) fn turn_to(&mut self, workspace: &Option<String>) {
        let form = self.form.take();
        if form
            .as_ref()
            .is_some_and(|form| form.workspace_id == *workspace)
        {
            self.form = form;
            return;
        }
        if let Some(other) = form {
            self.put_away.insert(other.workspace_id.clone(), other);
        }
        self.form = self.put_away.remove(workspace);
    }

    fn forms_mut(&mut self) -> impl Iterator<Item = &mut NewTaskForm> {
        self.form.iter_mut().chain(self.put_away.values_mut())
    }

    /// The comment line of the open detail.
    pub(crate) fn open_comment(&self) -> Option<&CommentDraft> {
        self.comments.get(self.selected.as_ref()?)
    }

    /// Updates task UI state for `event`; returns `true` when it closed the new-task form on screen.
    pub(crate) fn answered(&mut self, event: &Event) -> bool {
        match event {
            Event::TaskPane { ticket, .. } => {
                self.dispatching.remove(ticket);
                if self
                    .form
                    .as_ref()
                    .is_some_and(|form| form.submitting == Some(*ticket))
                {
                    return self.form.take().is_some_and(|form| form.shown);
                }
                self.put_away
                    .retain(|_, form| form.submitting != Some(*ticket));
                false
            }
            Event::OpenFailed { ticket } => {
                self.dispatching.remove(ticket);
                for form in self.forms_mut() {
                    if form.submitting.take_if(|sent| sent == ticket).is_some() {
                        form.awaiting_error = true;
                    }
                }
                for comment in self.comments.values_mut() {
                    comment.sending.take_if(|sent| sent == ticket);
                }
                false
            }
            Event::Problem { message, .. } => {
                for form in self.forms_mut() {
                    if form.awaiting_error {
                        form.awaiting_error = false;
                        form.error = Some(message.clone());
                    }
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
            Event::Notification {
                name: EventName::WorkspaceClosed,
                params,
            } => params
                .get("workspaceId")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|ws| self.keep_workspaces(|open| open != ws)),
            Event::Disconnected(_) => {
                self.reset_in_flight();
                false
            }
            Event::Connected(snapshot) => {
                self.reset_in_flight();
                let open: HashSet<&str> = snapshot
                    .workspaces
                    .iter()
                    .map(|w| w.workspace_id.as_str())
                    .collect();
                let mut closed = self.keep_workspaces(|ws| open.contains(ws));
                let live: HashSet<(&str, &str)> = snapshot
                    .tasks
                    .iter()
                    .filter_map(|t| {
                        Some((t.get("workspaceId")?.as_str()?, t.get("taskId")?.as_str()?))
                    })
                    .collect();
                if self
                    .selected
                    .as_ref()
                    .is_some_and(|(ws, id)| !live.contains(&(ws.as_str(), id.as_str())))
                {
                    self.selected = None;
                    self.state_menu = false;
                    closed = true;
                }
                closed
            }
            _ => false,
        }
    }

    fn reset_in_flight(&mut self) {
        self.moving.clear();
        self.dispatching.clear();
        for form in self.forms_mut() {
            let was_submitting = form.submitting.take().is_some();
            form.awaiting_error = false;
            if was_submitting {
                form.error = Some(ANSWER_LOST.to_owned());
            }
        }
        for comment in self.comments.values_mut() {
            comment.sending = None;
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
            let key = (workspace_id.to_owned(), task_id.to_owned());
            self.read_task(key.clone());
            if self.tasks_ui.selected.as_ref() != Some(&key) {
                self.tasks_ui.leave_task(cx);
                if !self.tasks_ui.comments.contains_key(&key) {
                    let draft = self.new_comment_draft(cx);
                    self.tasks_ui.comments.insert(key.clone(), draft);
                }
                self.tasks_ui.selected = Some(key);
            }
            cx.notify();
        }
    }

    fn read_task(&mut self, (workspace_id, task_id): (String, String)) {
        self.state.forget_task_load_failure(&workspace_id, &task_id);
        self.send(Command::LoadTask {
            workspace_id,
            task_id,
        });
    }

    /// A snapshot has the tasks but not the comments, attempts and history of the open one.
    pub(crate) fn read_open_task_again(&mut self) {
        if let Some(key) = self.tasks_ui.selected.clone() {
            self.read_task(key);
        }
    }

    fn new_comment_draft(&self, cx: &mut Context<Self>) -> CommentDraft {
        let palette = self.theme.palette();
        let field = new_form_field(palette, cx);
        field.update(cx, |field, _| field.style(palette, "Comment\u{2026}"));
        let subscription = cx.subscribe(&field, |this, _, event: &ComposerEvent, cx| match event {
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
        });
        CommentDraft {
            field,
            sending: None,
            sent: String::new(),
            accepted: false,
            _subscription: subscription,
        }
    }

    /// Empties the comment line of a task whose comment the engine accepted, unless the person has
    /// typed in it since, and drops it if the task was already left.
    pub(crate) fn sync_comment_drafts(&mut self, cx: &mut Context<Self>) {
        let mut drop_keys = Vec::new();
        for (key, comment) in &mut self.tasks_ui.comments {
            if std::mem::take(&mut comment.accepted) {
                comment.field.update(cx, |field, cx| {
                    if field.draft().text().trim() == comment.sent {
                        field.clear(cx);
                    }
                });
                if self.tasks_ui.selected.as_ref() != Some(key)
                    && comment.sending.is_none()
                    && comment.field.read(cx).draft().text().is_empty()
                {
                    drop_keys.push(key.clone());
                }
            }
        }
        for key in drop_keys {
            self.tasks_ui.comments.remove(&key);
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
        if comment.sending.is_some() || !self.require_connection(cx) {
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
        self.tasks_ui.leave_task(cx);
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
        let key = (workspace_id.to_owned(), task_id.to_owned());
        let command = Command::MoveTask {
            workspace_id: key.0.clone(),
            task_id: key.1.clone(),
            state,
            reason: client_policy::TASK_MOVE_REASON.to_owned(),
        };
        self.change_task(key, command, cx);
    }

    /// Lifts the block on a task. The engine says why when it does not.
    pub(crate) fn unblock_task(&mut self, key: (String, String), cx: &mut Context<Self>) {
        if self.tasks_ui.is_moving(&key.0, &key.1) {
            return;
        }
        let (workspace_id, task_id) = key.clone();
        let command = Command::UnblockTask {
            workspace_id,
            task_id,
        };
        self.change_task(key, command, cx);
    }

    fn change_task(&mut self, key: (String, String), command: Command, cx: &mut Context<Self>) {
        if self.send(command) {
            self.tasks_ui.moving.insert(key);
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
        self.tasks_ui.turn_to(&workspace_id);
        if let Some(form) = self.tasks_ui.form.as_mut() {
            form.shown = true;
            let title = form.title.clone();
            self.focus_field_when_drawn(&title, cx);
            self.tasks_ui.leave_task(cx);
            cx.notify();
            return;
        }
        let palette = self.theme.palette();
        let field = |cx: &mut Context<Self>| {
            let field = new_form_field(palette, cx);
            cx.subscribe(
                &field,
                |this, field, event: &ComposerEvent, cx| match event {
                    // Return adds a line in the text areas and creates nothing by itself.
                    ComposerEvent::Submit => field.update(cx, |field, cx| field.insert("\n", cx)),
                    ComposerEvent::Dismiss => this.escape_new_task(cx),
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
            shown: true,
            awaiting_error: false,
        };
        self.focus_field_when_drawn(&form.title, cx);
        // The detail would be under the form, with its controls still in reach of the Tab key.
        self.tasks_ui.leave_task(cx);
        self.tasks_ui.form = Some(form);
        cx.notify();
    }

    /// Escape closes an open choice first, else puts the form away; what was typed in it waits for
    /// the next "New task" of the workspace.
    pub(crate) fn escape_new_task(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.tasks_ui.form.as_mut() else {
            return;
        };
        if form.choice.take().is_some() {
            return cx.notify();
        }
        let fields = [
            &form.title,
            &form.description,
            &form.how_to_verify,
            &form.must_not_change,
        ];
        let keep = form.submitting.is_some() || !untouched(&fields, cx);
        self.leave_new_task(keep, cx);
    }

    pub(crate) fn close_new_task(&mut self, cx: &mut Context<Self>) {
        self.leave_new_task(false, cx);
    }

    fn leave_new_task(&mut self, keep: bool, cx: &mut Context<Self>) {
        if keep && let Some(form) = self.tasks_ui.form.as_mut() {
            form.shown = false;
        } else {
            self.tasks_ui.form = None;
        }
        self.field_request = None;
        self.focus_pane_or_window(cx);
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
            "escape" if self.tasks_ui.form_shown() => self.escape_new_task(cx),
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
        if self.front_modal() == Some(crate::workbench::Modal::FolderPicker) {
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
        if self.sheet_is_modal() || self.menus.any_open() || self.rename.is_some() {
            return;
        }
        if self.tasks_ui.form_shown() && self.destination == Destination::Tasks {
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
        let Some(form) = self.tasks_ui.form.as_ref() else {
            return;
        };
        let Some(workspace_id) = form.workspace_id.clone() else {
            return;
        };
        let how_to_verify = typed(&form.how_to_verify, cx);
        let missing = tasks::missing_required_fields(&title, &description, &must_not_change);
        let blocked = form.submitting.is_some()
            || !missing.is_empty()
            || (!form.workspace_default && form.harness.is_none());
        if blocked || !self.require_connection(cx) {
            return;
        }
        let Some(form) = self.tasks_ui.form.as_ref() else {
            return;
        };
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
pub(crate) mod tests;
