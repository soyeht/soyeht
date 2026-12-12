# ADR 0182: A chief opens panes in its own workspace

- Status: accepted
- Date: 2026-12-11
- Builds on ADR 0166 (the avatar is the workspace's chief), ADR 0143 (an unchecked package needs a
  person's acknowledgement), ADR 0126 (a pane replies once its process started), ADR 0075 (skills),
  contract 03 (tasks, the chief and R24, the mode ceiling), contract 08 (roles) and contract 11 (`web.open`).

## Context

The product's promise is a super-agent per workspace, an avatar the person talks to. In the demo the
avatar opens the panes itself while the person talks to it: a terminal for the logs, another agent for
a side job, the file under discussion, a page. Until now the chief had two ways to start something: a
task it dispatches (an agent in a worktree, tied to a board task) and `web.open`. Every other pane was
the person's: `pane.create` is outside the table of an agent and of a chief.

## Decision

1. **A new method, `agent.pane.open`, held by role `chief` only** (contract 23). It opens an agent pane
   with a chosen harness, a terminal or an editor, in the workspace of the chief's own pane. A web
   page stays `web.open`, which already gives any agent pane the page rules (a signed-in session
   asks the person); one way to open a page is enough.
2. **Only the chief.** A plain agent is a worker for one task: it asks for work through `agent.message`
   and the board, and a worker that made panes would be a second chief without the appointment a
   person makes. This is the rule `task.dispatch` already has (contract 03).
3. **The workspace is the chief's, by construction.** The engine reads it from the bound pane. The
   request may name it, and any other id is `forbidden_role`.
4. **Bounded by what already bounds an agent.** An agent pane's mode follows the executor rule of
   contract 03, R24 (never above the chief's own, never full access, which stays a person's decision),
   no field acknowledges a package, a workspace holds a ceiling of panes
   (`chiefOpenPanesCeiling`), and the chief's calls take the rate of an agent's messages
   (`agentMessagesPerWindow` in `agentMessageWindowSec`). No approval screen is added: the person
   sees the pane appear and can close it, as with any pane.
5. **Attributed through the event every client already draws.** `pane.created` carries the chief as
   its `actor`. No client changes, and no field is added to `Pane`.

## Why a method of its own, not `pane.create` for the chief

`pane.create` has fields a program must not hold: `cwd` (any folder), `acknowledgedPackage` (a person's
consent), `cols` and `rows`, `writingKind`, and a `permissionMode` with no ceiling. Allowing it for the
chief would mean denying each of them one by one inside a method made for a person, and the next field
added to it would be open to the chief until someone remembered. The new method has only the fields a
chief may set, so what it cannot do is what its schema does not say. It opens the pane with the same
code as `pane.create` (`create_process_pane` for an agent or a terminal, the editor's own open for a
file): one way to make a pane, two doors with different keys. The cost is one method in the contract,
its two types and a tool.

## Why this is safe enough

- A chief can already start agents (`task.dispatch`) in modes within its own and open web panes; this
  adds the same reach without a task.
- It cannot start more than it holds: the mode ceiling, the package consent and the person-only full
  access are enforced where a task enforces them, by the same code. A harness in a terminal
  would start the person's own CLI in whatever mode its configuration gives, which none of them
  bounds, so a terminal pane takes no `harness` from a chief (`forbidden_role`); the chief opens an
  agent pane for it.
- It cannot type into what it opens: `pane.input` stays the person's. A shell it opens is a place for
  the person to look at, and an agent it opens takes work through `agent.message` or a task.
- The flood is bounded by the ceiling and the rate, and the person closes any pane.
- A program that is not bound as the chief (a plain agent, a terminal binding) is refused; a program
  that is not bound at all is the person's, with the person's `pane.create` (contract 08, section
  2.4).

## Not decided here

Closing, moving or arranging panes by a chief, a pane count per kind, and whether a worker may one day
ask its chief to open a pane for it.
