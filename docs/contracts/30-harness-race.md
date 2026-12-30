# Contract 30 · A harness race

Status: v1, built on the Mac and on the Windows and Linux app. Decision: ADR 0185. Built on contract 03
(tasks, the worktree each dispatch makes, `task.move`), contract 08 (roles and the wire) and the
harness picker (which harnesses are installed and ready).

A person with several harnesses installed often wants to know which one does a job best. A race sends one
prompt to several of them at once, each in a pane and a worktree of its own, side by side, and the person
keeps the one they like.

## 1. What exists, and what this adds

The engine already starts an agent in its own worktree for a task (`task.create` with `createWorktree` and
`dispatch`) and already cancels a task (`task.move` to `cancelled`, which stops its turn). A race is those
two things done several times with one label, so the engine gains one optional field and no method.

| Piece | Where |
|---|---|
| A pane and a worktree for one harness | `task.create` with `dispatch` and `createWorktree` (contract 03). Unchanged. |
| The tasks of one race | `raceId` on `Task` and `TaskCreateParams`, an id the tasks of a race share. The engine only records it. |
| Which harnesses can race | The harness picker's ready group: installed, available and set up. |
| Start and keep | The client: shared rules in `contracts/vectors/harness-race.json`. |

## 2. Starting a race

The person writes a prompt in an agent pane's composer and chooses "Race this prompt" from the send
button's menu (the Mac's context menu; the Windows and Linux app opens the same choice with a click of
the send button's secondary button). The sheet lists the ready harnesses; the person picks `race.minHarnesses` to
`race.maxHarnesses` of them (`x-clientPolicy`). The client then makes one task for each, in turn:

- `title`: the shared label, the separator and the harness name. The label is `race.labelPrefix` and the
  first line of the prompt, its whitespace collapsed, cut to `race.promptChars` characters with an ellipsis.
  The dispatched pane is named like its task, so every pane of the race shows the same `race: ...` label.
- `description`: the whole prompt, which the dispatch sends as the agent's first message.
- `mustNotChange`: `race.mustNotChange`, because the field is required (contract 03).
- `executor`: that harness, not the workspace default.
- `createWorktree` and `dispatch`: true. Each harness works on its own branch, so the changes of one cannot
  reach another.
- `raceId`: one new id for the whole race.

A harness that cannot start (its worktree failed, say) is told to the person with its reason; the other
harnesses still run. The panes open in the workspace, next to the pane the prompt came from, as any
dispatched pane does.

## 3. Keeping one

Each pane of a race with another open pane shows "Keep this one" in its header. It asks first, naming what happens:
the other tasks are cancelled and their panes closed (the question counts the panes that close, or, when
none of the other tasks has a pane, the tasks that are cancelled); their worktrees and branches stay on disk (the
person cleans them as any task's, contract 03). On confirm the client, for each other open task of the
same `raceId` in the same workspace:

1. `task.move` to `cancelled` with the reason `race.cancelReason`, which stops the harness's turn and
   unbinds the pane;
2. `pane.close` on the pane, when the task has one.

A task that cannot be cancelled keeps its pane: the failure is shown and nothing is closed under work that
still counts (the Windows and Linux app closes a pane when the engine answers that its task is cancelled). The kept pane and its task are not touched, and the label stays on it. A pane that is not in a
race, or whose race has no other open task, shows no button.

A task that goes back to todo (its pane closed by hand, or released by its executor) leaves the race: the
engine clears its `raceId`. An agent that claims it later is an ordinary one, and "Keep this one" on a
sibling never closes its pane. A cancelled or completed task is out of the race by its state, as is a task
being cancelled.

## 4. Who may race

A person starts and keeps a race. A chief may create tasks with a `raceId` (the `task_create` tool takes
the field) and so start the same fan-out, but cancelling a task is a person's decision (contract 03), so
only the person keeps one.

## 5. Shared rules

`contracts/vectors/harness-race.json` holds the cases both clients pass: the label and the pane title, the
harnesses a race may use, when a race may start, and the plan of "Keep this one" with its question.
The numbers and texts are `x-clientPolicy.race`. The phone's composer does not offer a race for now.
