# ADR 0185: A prompt races several harnesses side by side

- Status: accepted
- Date: 2026-12-14
- Builds on contract 03 (tasks, worktrees, `task.move`), ADR 0182 (a chief opens panes) and the
  harness picker.

## Context

A person who has several harnesses installed cannot easily compare them on a real job. Doing it by hand
means opening panes, making worktrees, pasting the prompt into each and cleaning up afterwards. Other
tools offer this as one step. The engine already starts an agent in its own worktree for a task and
cancels a task, so every piece of a race exists except the shared label and the choice.

## Decision

1. **A race is a set of ordinary tasks that share a `raceId`.** Each is created with `createWorktree` and
   `dispatch`. The engine records the id and does nothing else with it: no new method, no table, no SQL
   migration (a task is stored as one JSON document).
2. **The client orchestrates start and keep.** Which harnesses are ready is the picker's rule; the label,
   the limits, the plan of "Keep this one" and the question are shared rules (`x-clientPolicy.race` and
   `contracts/vectors/harness-race.json`), passed by every client's tests.
3. **Keeping one cancels the others and closes their panes**, after a confirmation. Their worktrees and
   branches stay on disk, as for any cancelled task, so nothing the person might want is lost.
4. **The entry point is the composer's send button menu**, "Race this prompt", on the Mac. It adds no
   control to the composer row, so the row's width plan is unchanged, and the phone's composer does not
   offer it for now (the shared composer compiles the menu for the Mac only). The Windows and Linux app
   opens the same choice from the secondary click of its send button.
5. **A task leaves its race when it goes back to todo.** Closing a race pane by hand (or the executor
   releasing the task) returns the task to the board with no pane, and the engine clears its `raceId`
   in the same step. Otherwise an agent that claimed it later through `task_next` would look like a
   race pane, and "Keep this one" on a sibling would close that agent's pane. A cancelled task keeps
   the id for the record: its state already takes it out of the race. Dropping the id was chosen over
   cancelling the task because the person closed a pane, not the work, and the task stays claimable.
6. **The question counts what the person sees go.** It says how many panes close; when none of the
   other tasks has a pane, it says how many tasks are cancelled.

## Why not an engine method

A `race.start` method would have to open N panes, make N worktrees (each offloaded, each able to fail) and
keep a second recovery path beside the one `task.create` already has for a dispatch that stopped half way.
Doing it as tasks reuses that path, the board, the review flow and the permission ceiling, and a
failure of one harness leaves the others running. The cost is that the start is N requests, one after
another.

## Consequences

- A race pane is a task pane: it shows on the board, and its work can be reviewed and merged like any task.
- Cancelling the losers is a person's act (contract 03), so a chief can start a race but cannot keep one.
- A later engine method can replace the client's loop without changing the field or the vector.
