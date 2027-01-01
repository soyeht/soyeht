//! A harness race (contract 30): one prompt on several installed harnesses side by side, each as
//! a task with a worktree of its own, until the person keeps one pane. The cases are
//! `contracts/vectors/harness-race.json`, which the Mac passes too (`HarnessRace`).

use crate::{
    Command, Effect, State,
    commands::NewTask,
    harness_picker::{self, Group},
};
use soyeht_protocol::{
    HarnessInfo, HarnessSetupReason, Task, TaskExecutor, TaskPriority, TaskState,
    client_policy::{
        RACE_CANCEL_REASON, RACE_LABEL_PREFIX, RACE_MAX_HARNESSES, RACE_MIN_HARNESSES,
        RACE_MUST_NOT_CHANGE, RACE_PROMPT_CHARS, RACE_TITLE_SEPARATOR,
    },
};
use uuid::Uuid;

/// The shared label of a race's panes: the prefix and the first line of the prompt, its
/// whitespace collapsed and cut short with an ellipsis that counts in the limit.
pub fn label(prompt: &str) -> String {
    let line = prompt
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let limit = usize::try_from(RACE_PROMPT_CHARS).unwrap_or(usize::MAX);
    let short = if line.chars().count() > limit {
        let kept: String = line.chars().take(limit.saturating_sub(1)).collect();
        format!("{}\u{2026}", kept.trim_end())
    } else {
        line
    };
    format!("{RACE_LABEL_PREFIX}{short}")
}

/// A race pane's name: the shared label, then the harness it runs.
pub fn title(label: &str, harness: &str) -> String {
    format!("{label}{RACE_TITLE_SEPARATOR}{harness}")
}

/// The harnesses a race can start: the installed ones that are ready, in the picker's order. A task
/// cannot acknowledge a package that is downloaded unchecked (ADR 0143): that one starts in a pane
/// first.
pub fn candidates(harnesses: &[HarnessInfo]) -> Vec<&HarnessInfo> {
    harness_picker::layout(harnesses, "", None)
        .sections
        .into_iter()
        .find(|(group, _)| *group == Group::Ready)
        .map(|(_, items)| items)
        .unwrap_or_default()
        .into_iter()
        .filter(|harness| {
            harness.setup_reason != Some(HarnessSetupReason::RegistryPackageUnverified)
                || harness.package_locked == Some(true)
        })
        .collect()
}

/// The chosen harnesses that are still ready, in the order of `candidates`.
pub fn selected<'a>(candidates: &[&'a HarnessInfo], chosen: &[String]) -> Vec<&'a HarnessInfo> {
    candidates
        .iter()
        .copied()
        .filter(|harness| chosen.iter().any(|id| id == &harness.id))
        .collect()
}

/// A race needs a prompt within the limit and between the least and the most harnesses.
pub fn can_start(prompt: &str, selected: usize) -> bool {
    let wanted = usize::try_from(RACE_MIN_HARNESSES).unwrap_or(usize::MAX)
        ..=usize::try_from(RACE_MAX_HARNESSES).unwrap_or(0);
    !prompt.trim().is_empty() && crate::new_agent::prompt_fits(prompt) && wanted.contains(&selected)
}

/// The most harnesses a race takes.
pub fn most_harnesses() -> usize {
    usize::try_from(RACE_MAX_HARNESSES).unwrap_or(0)
}

/// The tasks of a race of `prompt` on `harnesses`, each dispatched to a worktree of its own and
/// sharing one race id.
pub fn tasks(workspace_id: &str, prompt: &str, harnesses: &[&HarnessInfo]) -> Vec<NewTask> {
    let label = label(prompt);
    let race_id = Uuid::new_v4().to_string();
    harnesses
        .iter()
        .map(|harness| NewTask {
            workspace_id: workspace_id.to_owned(),
            title: title(&label, &harness.name),
            description: prompt.to_owned(),
            how_to_verify: None,
            must_not_change: RACE_MUST_NOT_CHANGE.to_owned(),
            executor: Some(TaskExecutor {
                workspace_default: false,
                harness: Some(harness.id.clone()),
                model: None,
                effort: None,
                permission_mode: None,
            }),
            priority: TaskPriority::Medium,
            create_worktree: true,
            dependencies: Vec::new(),
            dispatch: true,
            race_id: Some(race_id.clone()),
        })
        .collect()
}

/// What keeping one pane of a race does to the others: each other open task of the race is
/// cancelled and its pane, when it has one, closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeepPlan {
    pub workspace_id: String,
    pub kept_task_id: String,
    /// The other open tasks of the race, and the pane of each.
    pub others: Vec<(String, Option<String>)>,
}

impl KeepPlan {
    /// The question the person is asked. It counts what the person sees go: the panes that
    /// close, or, when none of the other tasks has a pane, the tasks that are cancelled.
    pub fn question(&self) -> String {
        let panes = self
            .others
            .iter()
            .filter(|(_, pane)| pane.is_some())
            .count();
        match (panes, self.others.len()) {
            (1, _) => "Keep this one and close the other pane?".to_owned(),
            (0, 1) => "Keep this one and cancel the other task?".to_owned(),
            (0, tasks) => format!("Keep this one and cancel the other {tasks} tasks?"),
            (panes, _) => format!("Keep this one and close the other {panes} panes?"),
        }
    }

    /// What the question says happens.
    pub fn detail(&self) -> &'static str {
        "Their tasks are cancelled. Their worktrees and branches stay on disk."
    }
}

fn is_open(task: &Task) -> bool {
    !matches!(task.state, TaskState::Completed | TaskState::Cancelled)
}

impl State {
    /// The plan for keeping the race pane `pane_id`, or none when it is not a pane of a race
    /// that still has another open task.
    pub fn race_keep_plan(&self, pane_id: &str) -> Option<KeepPlan> {
        let in_race = |task: &Task| {
            is_open(task)
                && !self
                    .race_closing
                    .contains_key(&(task.workspace_id.clone(), task.task_id.clone()))
        };
        let kept = self
            .tasks
            .iter()
            .find(|task| task.owner_pane_id.as_deref() == Some(pane_id) && in_race(task))?;
        let race_id = kept.race_id.as_ref()?;
        let others: Vec<_> = self
            .tasks
            .iter()
            .filter(|task| {
                task.race_id.as_ref() == Some(race_id)
                    && task.workspace_id == kept.workspace_id
                    && task.task_id != kept.task_id
                    && in_race(task)
            })
            .map(|task| (task.task_id.clone(), task.owner_pane_id.clone()))
            .collect();
        (!others.is_empty()).then(|| KeepPlan {
            workspace_id: kept.workspace_id.clone(),
            kept_task_id: kept.task_id.clone(),
            others,
        })
    }

    /// Keeps one pane of a race: the requests that cancel the other tasks. A pane is closed
    /// only once the engine has cancelled its task (`race_closes`), so a task that could not be
    /// cancelled keeps its pane.
    pub fn keep_race(&mut self, plan: &KeepPlan) -> Vec<Command> {
        plan.others
            .iter()
            .map(|(task_id, pane_id)| {
                self.race_closing.insert(
                    (plan.workspace_id.clone(), task_id.clone()),
                    pane_id.clone(),
                );
                Command::MoveTask {
                    workspace_id: plan.workspace_id.clone(),
                    task_id: task_id.clone(),
                    state: TaskState::Cancelled,
                    reason: RACE_CANCEL_REASON.to_owned(),
                }
            })
            .collect()
    }

    /// The engine refused to cancel a race task: its pane stays, and nothing later closes it.
    pub(crate) fn race_cancel_failed(&mut self, workspace_id: &str, task_id: &str) {
        self.race_closing
            .remove(&(workspace_id.to_owned(), task_id.to_owned()));
    }

    /// The pane to close now that the engine moved `task`: the pane of a race task this client
    /// cancelled. Events for other states before `Cancelled` keep waiting for `Cancelled`.
    pub(crate) fn race_closes(&mut self, task: &Task) -> Vec<Effect> {
        if task.state != TaskState::Cancelled {
            return Vec::new();
        }
        // Task ids repeat across workspaces: the key is the pair.
        self.race_closing
            .remove(&(task.workspace_id.clone(), task.task_id.clone()))
            .and_then(|pane_id| task.owner_pane_id.clone().or(pane_id))
            .map(|pane_id| Effect::Send(Command::ClosePane { pane_id }))
            .into_iter()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{cases, strings, text};
    use serde_json::{Value, json};

    /// What a vector entry says, over the fields every such record has.
    fn filled(defaults: Value, entry: &Value) -> Value {
        let mut full = defaults;
        for (key, value) in entry.as_object().unwrap() {
            full[key] = value.clone();
        }
        full
    }

    fn harness(entry: &Value) -> HarnessInfo {
        let defaults = json!({"capabilities": [], "options": [], "authMethods": []});
        serde_json::from_value(filled(defaults, entry)).unwrap()
    }

    fn task(entry: &Value) -> Task {
        let defaults = json!({
            "title": "", "description": "", "mustNotChange": "", "priority": "medium",
            "dependencies": [], "currentAttempt": 0, "prContract": false, "createdAt": "",
            "createdBy": "you", "version": 1, "phrase": "",
        });
        serde_json::from_value(filled(defaults, entry)).unwrap()
    }

    #[test]
    fn the_labels_and_titles_are_the_vectors() {
        for case in cases("harness-race", "labels") {
            assert_eq!(label(text(&case["prompt"])), text(&case["label"]), "{case}");
        }
        for case in cases("harness-race", "titles") {
            let title = title(text(&case["label"]), text(&case["harness"]));
            assert_eq!(title, text(&case["title"]));
        }
    }

    #[test]
    fn the_harnesses_of_a_race_are_the_ready_ones_of_the_vector() {
        for case in cases("harness-race", "candidates") {
            let harnesses: Vec<HarnessInfo> = case["harnesses"]
                .as_array()
                .unwrap()
                .iter()
                .map(harness)
                .collect();
            let ids: Vec<&str> = candidates(&harnesses)
                .iter()
                .map(|harness| harness.id.as_str())
                .collect();
            assert_eq!(ids, strings(&case["ids"]), "{}", case["name"]);
        }
        for case in cases("harness-race", "start") {
            let selected = usize::try_from(case["selected"].as_u64().unwrap()).unwrap();
            assert_eq!(
                can_start(text(&case["prompt"]), selected),
                case["canStart"].as_bool().unwrap(),
                "{case}"
            );
        }
    }

    #[test]
    fn keeping_one_pane_is_the_plan_of_the_vector() {
        for case in cases("harness-race", "keep") {
            let mut state = State::default();
            state.tasks = case["tasks"].as_array().unwrap().iter().map(task).collect();
            let plan = state.race_keep_plan(text(&case["keeping"]));
            let name = &case["name"];
            let Some(expected) = case["plan"].as_object() else {
                assert_eq!(plan, None, "{name}");
                continue;
            };
            let plan = plan.unwrap_or_else(|| panic!("{name}"));
            assert_eq!(plan.kept_task_id, text(&expected["keptTaskId"]), "{name}");
            let cancelled: Vec<_> = plan.others.iter().map(|(id, _)| id.clone()).collect();
            assert_eq!(cancelled, strings(&expected["cancelTaskIds"]), "{name}");
            let closed: Vec<_> = plan
                .others
                .iter()
                .filter_map(|(_, pane)| pane.clone())
                .collect();
            assert_eq!(closed, strings(&expected["closePaneIds"]), "{name}");
            assert_eq!(plan.question(), text(&case["confirm"]), "{name}");
        }
    }

    #[test]
    fn a_pane_closes_only_once_its_task_is_cancelled() {
        let mut state = State::default();
        state.tasks = [
            json!({"workspaceId": "w", "taskId": "T1", "state": "in_progress", "ownerPaneId": "p1", "raceId": "r"}),
            json!({"workspaceId": "w", "taskId": "T2", "state": "in_progress", "ownerPaneId": "p2", "raceId": "r"}),
        ]
        .iter()
        .map(task)
        .collect();
        let plan = state.race_keep_plan("p1").unwrap();
        let commands = state.keep_race(&plan);
        assert!(matches!(
            commands.as_slice(),
            [Command::MoveTask { task_id, state: TaskState::Cancelled, .. }] if task_id == "T2"
        ));
        let mut in_flight = task(
            &json!({"workspaceId": "w", "taskId": "T2", "state": "in_progress", "ownerPaneId": "p2", "raceId": "r"}),
        );
        // An event for another state before Cancelled does not make the client forget the pane.
        assert!(state.race_closes(&in_flight).is_empty());
        in_flight.state = TaskState::Cancelled;
        assert_eq!(
            state.race_closes(&in_flight),
            [Effect::Send(Command::ClosePane {
                pane_id: "p2".into()
            })]
        );
        // Once closed, a repeated Cancelled event does not ask again.
        assert!(state.race_closes(&in_flight).is_empty());
    }

    #[test]
    fn selected_keeps_only_chosen_harnesses_that_are_still_ready() {
        let harnesses = [
            harness(&json!({
                "id": "a", "name": "Alpha", "available": true,
                "installed": true, "setupState": "ready"
            })),
            harness(&json!({
                "id": "b", "name": "Beta", "available": false,
                "installed": true, "setupState": "sign_in"
            })),
            harness(&json!({
                "id": "c", "name": "Charlie", "available": true,
                "installed": true, "setupState": "ready"
            })),
        ];
        let ready = candidates(&harnesses);
        let chosen = vec!["a".into(), "b".into()];
        let kept = selected(&ready, &chosen);
        let ids: Vec<&str> = kept.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(ids, ["a"]);
        assert!(!can_start("Fix it", kept.len()));
    }

    /// A race of two tasks in `workspace`: the first task's pane is `<tag>1`, the second's `<tag>2`.
    fn raced(workspace: &str, tag: &str) -> Vec<Task> {
        ["WS-1", "WS-2"]
            .iter()
            .enumerate()
            .map(|(index, id)| {
                task(&json!({
                    "workspaceId": workspace, "taskId": id, "state": "in_progress",
                    "ownerPaneId": format!("{tag}{}", index + 1), "raceId": format!("r-{workspace}"),
                }))
            })
            .collect()
    }

    /// Two workspaces whose races have the same task numbers, and the person keeping the first
    /// pane of workspace a's race.
    fn kept_in_a() -> State {
        let mut state = State::default();
        state.tasks = [raced("a", "p"), raced("b", "q")].concat();
        let plan = state.race_keep_plan("p1").unwrap();
        state.keep_race(&plan);
        state
    }

    fn cancelled(workspace: &str, task_id: &str) -> Task {
        task(
            &json!({"workspaceId": workspace, "taskId": task_id, "state": "cancelled",
            "raceId": format!("r-{workspace}")}),
        )
    }

    #[test]
    fn a_task_being_cancelled_is_out_of_the_race_until_the_engine_refuses() {
        let mut state = kept_in_a();
        assert_eq!(state.race_keep_plan("p2"), None);
        assert_eq!(state.race_keep_plan("p1"), None);
        state.apply(crate::event::Event::TaskMoveFailed {
            workspace_id: "a".into(),
            task_id: "WS-2".into(),
        });
        assert!(state.race_keep_plan("p2").is_some());
    }

    #[test]
    fn a_cancel_that_failed_closes_no_pane_when_the_same_task_number_is_cancelled_elsewhere() {
        let mut state = kept_in_a();
        // The engine refused: the pane stays and nothing remembers it.
        state.apply(crate::event::Event::TaskMoveFailed {
            workspace_id: "a".into(),
            task_id: "WS-2".into(),
        });
        // Task ids repeat across workspaces: the other workspace's WS-2 closes nothing of A's.
        assert!(state.race_closes(&cancelled("b", "WS-2")).is_empty());
        assert!(state.race_closes(&cancelled("a", "WS-2")).is_empty());
    }

    #[test]
    fn a_race_task_of_another_workspace_with_the_same_number_does_not_close_the_pane() {
        let mut state = kept_in_a();
        assert!(state.race_closes(&cancelled("b", "WS-2")).is_empty());
        assert_eq!(
            state.race_closes(&cancelled("a", "WS-2")),
            [Effect::Send(Command::ClosePane {
                pane_id: "p2".into()
            })]
        );
    }

    #[test]
    fn a_connection_that_ends_forgets_the_cancels_in_flight() {
        let mut state = State::default();
        state.tasks = raced("a", "p");
        let plan = state.race_keep_plan("p1").unwrap();
        state.keep_race(&plan);
        state.apply(crate::event::Event::Disconnected("gone".into()));
        assert!(state.race_closes(&cancelled("a", "WS-2")).is_empty());
    }

    #[test]
    fn two_races_kept_back_to_back_both_close_their_panes() {
        let mut state = State::default();
        state.tasks = [raced("a", "p"), raced("b", "q")].concat();
        let first = state.race_keep_plan("p1").unwrap();
        let second = state.race_keep_plan("q1").unwrap();
        state.keep_race(&first);
        state.keep_race(&second);
        let closes =
            |state: &mut State, workspace: &str| state.race_closes(&cancelled(workspace, "WS-2"));
        assert_eq!(
            closes(&mut state, "a"),
            [Effect::Send(Command::ClosePane {
                pane_id: "p2".into()
            })]
        );
        assert_eq!(
            closes(&mut state, "b"),
            [Effect::Send(Command::ClosePane {
                pane_id: "q2".into()
            })]
        );
    }

    #[test]
    fn keeping_while_another_task_has_no_pane_tracks_cancel_and_closes_a_late_pane() {
        let mut state = State::default();
        state.tasks = [
            task(
                &json!({"workspaceId": "w", "taskId": "T1", "state": "in_progress",
                "ownerPaneId": "p1", "raceId": "r-w"}),
            ),
            task(&json!({"workspaceId": "w", "taskId": "T2", "state": "todo", "raceId": "r-w"})),
        ]
        .into();
        let plan = state.race_keep_plan("p1").unwrap();
        state.keep_race(&plan);
        assert_eq!(state.race_keep_plan("p1"), None);
        state.apply(crate::event::Event::TaskMoveFailed {
            workspace_id: "w".into(),
            task_id: "T2".into(),
        });
        let plan = state.race_keep_plan("p1").unwrap();
        state.keep_race(&plan);
        assert_eq!(state.race_keep_plan("p1"), None);
        let mut attached = cancelled("w", "T2");
        attached.owner_pane_id = Some("p2".into());
        let expected = [Effect::Send(Command::ClosePane {
            pane_id: "p2".into(),
        })];
        assert_eq!(state.race_closes(&attached), expected);
        assert!(state.race_closes(&attached).is_empty());
    }

    #[test]
    fn a_race_makes_one_dispatched_task_for_each_harness_under_one_id() {
        let harnesses = [
            harness(&json!({"id": "a", "name": "Alpha", "available": true})),
            harness(&json!({"id": "b", "name": "Beta", "available": true})),
        ];
        let made = tasks("w", "Fix the login bug", &[&harnesses[0], &harnesses[1]]);
        let titles: Vec<_> = made.iter().map(|task| task.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "race: Fix the login bug \u{b7} Alpha",
                "race: Fix the login bug \u{b7} Beta"
            ]
        );
        assert!(
            made.iter()
                .all(|task| task.dispatch && task.create_worktree)
        );
        assert_eq!(made[0].race_id, made[1].race_id);
        assert!(made[0].race_id.is_some());
        let harness_of = |task: &NewTask| task.executor.as_ref().and_then(|e| e.harness.clone());
        assert_eq!(harness_of(&made[1]).as_deref(), Some("b"));
    }

    #[test]
    fn a_race_offers_no_package_that_was_not_acknowledged() {
        let harnesses = [
            ("plain", None),
            ("locked", Some(true)),
            ("unchecked", Some(false)),
        ];
        let harnesses = harnesses.map(|(id, locked)| {
            let mut offered = harness(&json!({
                "id": id, "name": id, "available": true, "installed": true,
                "setupState": "not_checked"
            }));
            offered.package_locked = locked;
            offered.setup_reason = locked.map(|_| HarnessSetupReason::RegistryPackageUnverified);
            offered
        });
        let offered = candidates(&harnesses);
        let ids: Vec<&str> = offered.iter().map(|harness| harness.id.as_str()).collect();
        assert_eq!(ids, ["locked", "plain"]);
    }
}
